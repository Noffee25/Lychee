//! Small X11 jobs for the tray and its drop-down (on XWayland in Wayland sessions): where the
//! usable part of a screen is, placing the drop-down, and the startup ids GNOME accepts as
//! activation tokens.

use std::sync::atomic::{AtomicU32, Ordering};

use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, PropMode, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use super::Rect;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// A connection to the X display named by `DISPLAY`, with its default screen's root window.
pub struct Display {
    pub(crate) conn: RustConnection,
    pub(crate) root: u32,
    pub(crate) screen: usize,
}

impl Display {
    pub fn open() -> Result<Display> {
        let (conn, screen) = RustConnection::connect(None)?;
        let root = conn.setup().roots[screen].root;
        Ok(Display { conn, root, screen })
    }

    pub(crate) fn atom(&self, name: &str) -> Result<u32> {
        Ok(self.conn.intern_atom(false, name.as_bytes())?.reply()?.atom)
    }

    fn cardinals(&self, window: u32, property: &str) -> Option<Vec<u32>> {
        let atom = self.atom(property).ok()?;
        let reply = self.conn.get_property(false, window, atom, AtomEnum::CARDINAL, 0, 1024).ok()?.reply().ok()?;
        let values: Vec<u32> = reply.value32()?.collect();
        (!values.is_empty()).then_some(values)
    }

    /// The monitors, from RandR, or the whole root window without it.
    fn monitors(&self) -> Vec<Rect> {
        let monitors = self
            .conn
            .randr_get_monitors(self.root, true)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| {
                r.monitors
                    .iter()
                    .map(|m| Rect::new(m.x.into(), m.y.into(), m.width.into(), m.height.into()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if !monitors.is_empty() {
            return monitors;
        }
        let screen = &self.conn.setup().roots[self.screen];
        vec![Rect::new(0, 0, screen.width_in_pixels.into(), screen.height_in_pixels.into())]
    }

    /// The usable part of the monitor at `(x, y)`: without the top bar, docks and panels.
    pub fn work_area(&self, x: i32, y: i32) -> Rect {
        let monitors = self.monitors();
        let monitor = monitors.iter().find(|m| m.contains(x, y)).or(monitors.first()).copied().unwrap_or_default();
        let desktop = self.cardinals(self.root, "_NET_CURRENT_DESKTOP").and_then(|d| d.first().copied()).unwrap_or(0);
        // Mutter publishes one work area per monitor; `_NET_WORKAREA` covers all of them at once.
        if let Some(areas) = self.cardinals(self.root, &format!("_GTK_WORKAREAS_D{desktop}")) {
            let mut areas = areas.chunks_exact(4).map(|a| Rect::new(a[0] as i32, a[1] as i32, a[2] as i32, a[3] as i32));
            if let Some(area) = areas.find_map(|a| a.intersect(&monitor)) {
                return area;
            }
        }
        if let Some(areas) = self.cardinals(self.root, "_NET_WORKAREA") {
            let i = desktop as usize * 4;
            if let Some(a) = areas.get(i..i + 4) {
                if let Some(area) = Rect::new(a[0] as i32, a[1] as i32, a[2] as i32, a[3] as i32).intersect(&monitor) {
                    return area;
                }
            }
        }
        monitor
    }

    /// Get the (unmapped) drop-down ready to be mapped at `x`, `y`, with `shadow` pixels of
    /// transparent shadow around what is seen. The window manager is told that this position is
    /// meant (or GNOME centres the window), that the shadow isn't part of the window (as GTK does,
    /// so the visible part goes right under the top bar), and to keep the window above the others
    /// and out of the dash, the taskbar and Alt+Tab. Window managers drop the state when a window
    /// is hidden, so this is done before every map.
    pub fn prepare_drop_down(&self, window: u32, x: i32, y: i32, shadow: u32) -> Result<()> {
        use x11rb::properties::{WmSizeHints, WmSizeHintsSpecification};
        use x11rb::protocol::xproto::ConfigureWindowAux;
        let mut hints = WmSizeHints::get_normal_hints(&self.conn, window)?.reply()?.unwrap_or_default();
        hints.position = Some((WmSizeHintsSpecification::UserSpecified, x, y));
        hints.set_normal_hints(&self.conn, window)?;
        self.conn.configure_window(window, &ConfigureWindowAux::new().x(x).y(y))?;
        let extents = self.atom("_GTK_FRAME_EXTENTS")?;
        self.conn.change_property32(PropMode::REPLACE, window, extents, AtomEnum::CARDINAL, &[shadow; 4])?;
        let state = ["_NET_WM_STATE_ABOVE", "_NET_WM_STATE_SKIP_TASKBAR", "_NET_WM_STATE_SKIP_PAGER"]
            .into_iter()
            .map(|name| self.atom(name))
            .collect::<Result<Vec<u32>>>()?;
        let net_wm_state = self.atom("_NET_WM_STATE")?;
        // Checked, so it has all happened before the toolkit maps the window on its connection.
        self.conn.change_property32(PropMode::REPLACE, window, net_wm_state, AtomEnum::ATOM, &state)?.check()?;
        Ok(())
    }

    /// The X server's current time, read from the timestamp of a property change.
    fn server_time(&self, window: u32) -> Result<u32> {
        let atom = self.atom("_LYCHEE_TIME")?;
        self.conn.change_property8(PropMode::APPEND, window, atom, AtomEnum::STRING, &[])?;
        self.conn.flush()?;
        loop {
            if let x11rb::protocol::Event::PropertyNotify(e) = self.conn.wait_for_event()? {
                if e.window == window && e.atom == atom {
                    return Ok(e.time);
                }
            }
        }
    }

    /// Announce a launch (the freedesktop startup notification protocol) stamped with the current
    /// time and return its id. GNOME's Wayland side takes such an id as an xdg-activation token, so
    /// a click in the drop-down (an X11 window) can bring the main window (a Wayland one) to the
    /// front, as launching an app from an X11 program would.
    pub fn startup_id(&self) -> Result<String> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let window = self.conn.generate_id()?;
        let aux = CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        self.conn.create_window(0, window, self.root, -1, -1, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &aux)?;
        let result = (|| {
            let time = self.server_time(window)?;
            let id = format!(
                "lychee-{}-{}_TIME{time}",
                std::process::id(),
                COUNT.fetch_add(1, Ordering::Relaxed)
            );
            let message = format!("new: ID=\"{id}\" NAME=\"Lychee\" SCREEN={} TIMESTAMP={time}", self.screen);
            self.broadcast_startup_info(window, &message)?;
            Ok(id)
        })();
        let _ = self.conn.destroy_window(window);
        let _ = self.conn.flush();
        result
    }

    /// Send a startup notification message: 20-byte pieces to the root window, the first as
    /// `_NET_STARTUP_INFO_BEGIN`, the rest as `_NET_STARTUP_INFO`, ending with a nul byte.
    fn broadcast_startup_info(&self, window: u32, message: &str) -> Result<()> {
        let begin = self.atom("_NET_STARTUP_INFO_BEGIN")?;
        let more = self.atom("_NET_STARTUP_INFO")?;
        let mut bytes = message.as_bytes().to_vec();
        bytes.push(0);
        for (i, chunk) in bytes.chunks(20).enumerate() {
            let mut data = [0u8; 20];
            data[..chunk.len()].copy_from_slice(chunk);
            let event = ClientMessageEvent::new(8, window, if i == 0 { begin } else { more }, data);
            self.conn.send_event(false, self.root, EventMask::PROPERTY_CHANGE, event)?;
        }
        self.conn.flush()?;
        Ok(())
    }
}
