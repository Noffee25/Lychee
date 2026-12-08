//! A tray icon by the XEmbed system tray protocol (freedesktop "System Tray Protocol
//! Specification" 0.3).
//!
//! GNOME's AppIndicator extension still hosts these "legacy" icons, and unlike
//! StatusNotifierItems they receive the click itself: GNOME Shell sends the button press to the
//! icon's window, and keeps that window where the icon is on screen. The icon draws itself.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{
    AtomEnum, BackPixmap, ChangeWindowAttributesAux, ClientMessageEvent, ClipOrdering, ColormapAlloc,
    ConnectionExt as _, CreateGCAux, CreateWindowAux, EventMask, ImageFormat, ImageOrder, PropMode, Rectangle,
    WindowClass,
};
use x11rb::wrapper::ConnectionExt as _;

use super::x11::Display;
use super::{Icon, Rect, TrayEvent};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

const REQUEST_DOCK: u32 = 0;
const XEMBED_MAPPED: u32 = 1;

struct Atoms {
    selection: u32,
    opcode: u32,
    visual: u32,
    compositor: u32,
    manager: u32,
    xembed_info: u32,
    net_wm_name: u32,
    net_wm_pid: u32,
    utf8: u32,
}

/// What the drawing needs to know about the window.
struct Surface {
    window: u32,
    gc: u32,
    depth: u8,
    /// The visual has an alpha channel, so the icon is drawn on a transparent background.
    alpha: bool,
    width: u16,
    height: u16,
}

pub(super) struct XEmbed {
    display: Arc<Display>,
    atoms: Atoms,
    icon: Icon,
    events: Sender<TrayEvent>,
    surface: Option<Surface>,
    manager: Option<u32>,
    /// The tray's window that ours is in.
    socket: Option<u32>,
    /// The icon's outline is cut out of `socket` (see `dock`).
    cut_out: bool,
    /// Our window, for whoever wants to remove the icon from another thread.
    window_id: Arc<AtomicU32>,
}

impl XEmbed {
    pub fn new(icon: Icon, events: Sender<TrayEvent>, window_id: Arc<AtomicU32>) -> Result<XEmbed> {
        let display = Display::open()?;
        let atoms = Atoms {
            selection: display.atom(&format!("_NET_SYSTEM_TRAY_S{}", display.screen))?,
            opcode: display.atom("_NET_SYSTEM_TRAY_OPCODE")?,
            visual: display.atom("_NET_SYSTEM_TRAY_VISUAL")?,
            compositor: display.atom(&format!("_NET_WM_CM_S{}", display.screen))?,
            manager: display.atom("MANAGER")?,
            xembed_info: display.atom("_XEMBED_INFO")?,
            net_wm_name: display.atom("_NET_WM_NAME")?,
            net_wm_pid: display.atom("_NET_WM_PID")?,
            utf8: display.atom("UTF8_STRING")?,
        };
        // A tray that starts later announces itself with a MANAGER message to the root window.
        display.conn.change_window_attributes(
            display.root,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY),
        )?;
        display.conn.flush()?;
        Ok(XEmbed {
            display: Arc::new(display),
            atoms,
            icon,
            events,
            surface: None,
            manager: None,
            socket: None,
            cut_out: false,
            window_id,
        })
    }

    /// The display, so another thread can remove the icon.
    pub fn display(&self) -> Arc<Display> {
        self.display.clone()
    }

    /// Dock with the tray if there is one, or wait up to `timeout` (forever with `None`) for one.
    pub fn wait_for_tray(&mut self, timeout: Option<Duration>) -> Result<bool> {
        let owner = self.display.conn.get_selection_owner(self.atoms.selection)?.reply()?.owner;
        if owner != 0 {
            self.dock(owner)?;
            return Ok(true);
        }
        let deadline = timeout.and_then(|t| Instant::now().checked_add(t));
        while deadline.is_none_or(|d| Instant::now() < d) {
            while let Some(event) = self.display.conn.poll_for_event()? {
                self.handle(event)?;
            }
            if self.manager.is_some() {
                return Ok(true);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(false)
    }

    /// Handle events until the connection closes or the icon window is destroyed.
    pub fn run(mut self) -> Result<()> {
        loop {
            let event = self.display.conn.wait_for_event()?;
            if let Event::DestroyNotify(e) = &event {
                if self.surface.as_ref().is_some_and(|s| s.window == e.window) {
                    return Ok(());
                }
            }
            self.handle(event)?;
        }
    }

    fn handle(&mut self, event: Event) -> Result<()> {
        match event {
            Event::ClientMessage(e) if e.type_ == self.atoms.manager => {
                let data = e.data.as_data32();
                if data[1] == self.atoms.selection && self.manager != Some(data[2]) {
                    self.dock(data[2])?;
                }
            }
            Event::DestroyNotify(e) if self.manager == Some(e.window) => {
                // The tray went away (GNOME Shell restarted, the extension was turned off). Our window
                // goes back to the root window: keep it off screen until the next tray.
                self.manager = None;
                if let Some(s) = &self.surface {
                    self.display.conn.unmap_window(s.window)?;
                    self.display.conn.flush()?;
                }
                let _ = self.events.send(TrayEvent::Shown(false));
            }
            Event::ConfigureNotify(e) => {
                if let Some(s) = self.surface.as_mut().filter(|s| s.window == e.window) {
                    if (s.width, s.height) != (e.width, e.height) {
                        (s.width, s.height) = (e.width, e.height);
                        self.draw()?;
                    }
                }
            }
            Event::Expose(e) if e.count == 0 && self.surface.as_ref().is_some_and(|s| s.window == e.window) => {
                self.draw()?;
            }
            // In the tray's window, or back on the root window after the tray went away.
            Event::ReparentNotify(e) if self.surface.as_ref().is_some_and(|s| s.window == e.window) => {
                self.socket = (e.parent != self.display.root).then_some(e.parent);
                self.draw()?;
            }
            // Buttons 4 to 7 are the scroll wheel.
            Event::ButtonPress(e) if (1..=3).contains(&e.detail) => {
                tracing::trace!("button press on {:#x}", e.event);
                if let Some(s) = self.surface.as_ref().filter(|s| s.window == e.event) {
                    let (w, h) = (i32::from(s.width), i32::from(s.height));
                    let icon = match self.display.conn.translate_coordinates(s.window, self.display.root, 0, 0)?.reply() {
                        Ok(r) => Rect::new(r.dst_x.into(), r.dst_y.into(), w, h),
                        Err(_) => Rect::new(i32::from(e.root_x) - w / 2, i32::from(e.root_y) - h / 2, w, h),
                    };
                    let area = self.display.work_area(icon.x + w / 2, icon.y + h / 2);
                    tracing::debug!("tray icon clicked (button {}): icon {icon:?}, work area {area:?}", e.detail);
                    let _ = self.events.send(TrayEvent::Clicked { icon, area, scale: 1.0 });
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Ask the tray `manager` to embed our window (made with the visual it asks for).
    fn dock(&mut self, manager: u32) -> Result<()> {
        let conn = &self.display.conn;
        // Hear when it goes away.
        conn.change_window_attributes(manager, &ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY))?;
        let screen = &conn.setup().roots[self.display.screen];
        let wanted = conn
            .get_property(false, manager, self.atoms.visual, AtomEnum::VISUALID, 0, 1)?
            .reply()
            .ok()
            .and_then(|r| r.value32().and_then(|mut v| v.next()))
            .filter(|&v| v != 0);
        let (visual, depth) = wanted
            .and_then(|id| {
                screen.allowed_depths.iter().find(|d| d.visuals.iter().any(|v| v.visual_id == id)).map(|d| (id, d.depth))
            })
            .unwrap_or((screen.root_visual, screen.root_depth));
        let alpha = depth == 32;
        // GNOME Shell asks for the default visual and shows the icon on a square of the panel's
        // colour (black on most themes). Don't try a 32-bit window there: GNOME Shell fails to make
        // the window it puts such an icon in, and the X error that follows ends the whole shell.
        // Its compositor leaves out what a window's shape leaves out, so the icon's outline is cut
        // out of the tray's window instead.
        self.cut_out = !alpha && self.tray_is_compositor(manager);

        if self.surface.as_ref().is_none_or(|s| s.depth != depth) {
            if let Some(old) = self.surface.take() {
                conn.destroy_window(old.window)?;
            }
            let window = conn.generate_id()?;
            let mut aux = CreateWindowAux::new()
                .border_pixel(0)
                .event_mask(EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY | EventMask::BUTTON_PRESS);
            // A transparent background for an alpha visual; otherwise the tray's own background.
            aux = if alpha { aux.background_pixel(0) } else { aux.background_pixmap(BackPixmap::PARENT_RELATIVE) };
            if visual != screen.root_visual {
                let colormap = conn.generate_id()?;
                conn.create_colormap(ColormapAlloc::NONE, colormap, screen.root, visual)?;
                aux = aux.colormap(colormap);
            }
            conn.create_window(depth, window, screen.root, 0, 0, 22, 22, 0, WindowClass::INPUT_OUTPUT, visual, &aux)?;
            conn.change_property32(PropMode::REPLACE, window, self.atoms.xembed_info, self.atoms.xembed_info, &[0, XEMBED_MAPPED])?;
            conn.change_property8(PropMode::REPLACE, window, AtomEnum::WM_CLASS, AtomEnum::STRING, b"lychee\0Lychee\0")?;
            conn.change_property8(PropMode::REPLACE, window, AtomEnum::WM_NAME, AtomEnum::STRING, b"Lychee")?;
            conn.change_property8(PropMode::REPLACE, window, self.atoms.net_wm_name, self.atoms.utf8, b"Lychee")?;
            conn.change_property32(PropMode::REPLACE, window, self.atoms.net_wm_pid, AtomEnum::CARDINAL, &[std::process::id()])?;
            let gc = conn.generate_id()?;
            conn.create_gc(gc, window, &CreateGCAux::new())?;
            self.surface = Some(Surface { window, gc, depth, alpha, width: 22, height: 22 });
            self.window_id.store(window, Ordering::Relaxed);
        }
        let window = self.surface.as_ref().map(|s| s.window).unwrap_or_default();
        let request = ClientMessageEvent::new(32, manager, self.atoms.opcode, [0, REQUEST_DOCK, window, 0, 0]);
        conn.send_event(false, manager, EventMask::NO_EVENT, request)?;
        conn.flush()?;
        self.manager = Some(manager);
        let cut_out = self.cut_out;
        tracing::debug!("docked in the system tray (window {window:#x}, depth {depth}, outline cut out: {cut_out})");
        let _ = self.events.send(TrayEvent::Shown(true));
        Ok(())
    }

    /// Whether the tray `manager` belongs to the compositing manager (GNOME Shell's does). The
    /// X server gives each client its own range of window ids, so then the two windows' ids share
    /// the part above the resource id mask.
    fn tray_is_compositor(&self, manager: u32) -> bool {
        let conn = &self.display.conn;
        let client = !conn.setup().resource_id_mask;
        let owner = conn.get_selection_owner(self.atoms.compositor).ok().and_then(|c| c.reply().ok());
        owner.is_some_and(|o| o.owner != 0 && o.owner & client == manager & client)
    }

    fn draw(&self) -> Result<()> {
        let Some(s) = &self.surface else { return Ok(()) };
        let conn = &self.display.conn;
        let (w, h) = (usize::from(s.width), usize::from(s.height));
        if w == 0 || h == 0 {
            return Ok(());
        }
        let n = w.min(h);
        let icon = self.icon.scaled_argb(n as u32);
        let (left, top) = ((w - n) / 2, (h - n) / 2);
        let socket = self.socket.filter(|_| self.cut_out);
        // Without alpha, blend onto what the tray shows behind the window (unless the outline is
        // cut out: then nothing around the icon shows).
        let background = if s.alpha || socket.is_some() {
            None
        } else {
            conn.clear_area(false, s.window, 0, 0, 0, 0)?;
            conn.get_image(ImageFormat::Z_PIXMAP, s.window, 0, 0, s.width, s.height, !0)?.reply().ok().map(|r| r.data)
        };
        let lsb = conn.setup().image_byte_order == ImageOrder::LSB_FIRST;
        let mut data = Vec::with_capacity(w * h * 4);
        let mut outline = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let inside = (left..left + n).contains(&x) && (top..top + n).contains(&y);
                let px = if inside { icon[(y - top) * n + (x - left)] } else { 0 };
                let px = if socket.is_some() {
                    // A shape has no soft edges: it keeps the pixels the icon covers at least half of.
                    if px >> 24 >= 0x80 {
                        add_pixel(&mut outline, x as i16, y as i16);
                        opaque(px)
                    } else {
                        0
                    }
                } else if let Some(bg) = &background {
                    let i = (y * w + x) * 4;
                    let under = bg.get(i..i + 4).map(|b| {
                        let v = [b[0], b[1], b[2], b[3]];
                        if lsb { u32::from_le_bytes(v) } else { u32::from_be_bytes(v) }
                    });
                    over(px, under.unwrap_or(0))
                } else {
                    px
                };
                data.extend_from_slice(&if lsb { px.to_le_bytes() } else { px.to_be_bytes() });
            }
        }
        conn.put_image(ImageFormat::Z_PIXMAP, s.window, s.gc, s.width, s.height, 0, 0, 0, s.depth, &data)?;
        if let Some(socket) = socket {
            // Our window sits at the top left of the tray's, which has the same size.
            conn.shape_rectangles(shape::SO::SET, shape::SK::BOUNDING, ClipOrdering::UNSORTED, socket, 0, 0, &outline)?;
        }
        conn.flush()?;
        Ok(())
    }
}

/// Add a pixel to a shape made of one-pixel-high runs, built row by row from the left.
fn add_pixel(shape: &mut Vec<Rectangle>, x: i16, y: i16) {
    match shape.last_mut() {
        Some(r) if r.y == y && r.x + r.width as i16 == x => r.width += 1,
        _ => shape.push(Rectangle { x, y, width: 1, height: 1 }),
    }
}

/// A premultiplied ARGB pixel's colour, fully opaque.
fn opaque(px: u32) -> u32 {
    let a = px >> 24;
    if a == 0 {
        return 0xff00_0000;
    }
    let channel = |shift: u32| (((px >> shift) & 0xff) * 255 / a).min(255) << shift;
    0xff00_0000 | channel(16) | channel(8) | channel(0)
}

/// A premultiplied ARGB pixel over an opaque background pixel.
fn over(px: u32, under: u32) -> u32 {
    let a = px >> 24;
    let channel = |shift: u32| {
        let top = (px >> shift) & 0xff;
        let bottom = (under >> shift) & 0xff;
        (top + bottom * (255 - a) / 255).min(255) << shift
    };
    0xff00_0000 | channel(16) | channel(8) | channel(0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn blends_premultiplied_pixels() {
        assert_eq!(super::over(0xff11_2233, 0x00ff_ffff), 0xff11_2233);
        assert_eq!(super::over(0, 0x0012_3456), 0xff12_3456);
        // Half-transparent white over black.
        assert_eq!(super::over(0x8080_8080, 0), 0xff80_8080);
    }

    #[test]
    fn makes_pixels_opaque() {
        assert_eq!(super::opaque(0xff11_2233), 0xff11_2233);
        // Half-transparent white.
        assert_eq!(super::opaque(0x8080_8080), 0xffff_ffff);
        assert_eq!(super::opaque(0x8040_2000), 0xff7f_3f00);
    }

    #[test]
    fn builds_shapes_from_runs() {
        let mut shape = Vec::new();
        for (x, y) in [(1, 0), (2, 0), (3, 0), (5, 0), (0, 1)] {
            super::add_pixel(&mut shape, x, y);
        }
        let runs: Vec<_> = shape.iter().map(|r| (r.x, r.y, r.width, r.height)).collect();
        assert_eq!(runs, [(1, 0, 3, 1), (5, 0, 1, 1), (0, 1, 1, 1)]);
    }
}
