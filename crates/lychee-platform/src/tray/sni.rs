//! A StatusNotifierItem: the D-Bus tray icon of KDE, wlroots bars, Xfce, Cinnamon, Budgie and
//! GNOME's AppIndicator extension.
//!
//! It has no menu: every click (Activate, SecondaryActivate, ContextMenu) opens the drop-down at
//! the point the host passes. GNOME's extension calls Activate only on a double click, which is
//! why GNOME gets an XEmbed icon instead when its legacy tray is on.

use std::sync::Mutex;

use crossbeam_channel::Sender;
use zbus::blocking::Connection;
use zbus::blocking::fdo::DBusProxy;
use zbus::names::BusName;
use zbus::object_server::SignalEmitter;

use super::x11::Display;
use super::{Icon, Rect, TrayEvent, unpremultiply};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const PATH: &str = "/StatusNotifierItem";

/// `IconPixmap`: (width, height, ARGB32 in network byte order).
type Pixmap = (i32, i32, Vec<u8>);

struct Item {
    pixmaps: Vec<Pixmap>,
    tooltip: String,
    events: Sender<TrayEvent>,
    /// For the usable screen area around the click.
    display: Option<Mutex<Display>>,
}

impl Item {
    fn clicked(&self, x: i32, y: i32) {
        let area = self.display.as_ref().and_then(|d| d.lock().ok()).map(|d| d.work_area(x, y));
        let icon = Rect::new(x, y, 1, 1);
        let _ = self.events.send(TrayEvent::Clicked { icon, area: area.unwrap_or(icon), scale: 1.0 });
    }
}

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }

    #[zbus(property)]
    fn id(&self) -> &str {
        "lychee"
    }

    #[zbus(property)]
    fn title(&self) -> &str {
        "Lychee"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }

    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<Pixmap> {
        self.pixmaps.clone()
    }

    #[zbus(property)]
    fn overlay_icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn attention_icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn tool_tip(&self) -> (String, Vec<Pixmap>, String, String) {
        (String::new(), Vec::new(), "Lychee".into(), self.tooltip.clone())
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    fn activate(&self, x: i32, y: i32) {
        self.clicked(x, y);
    }

    fn secondary_activate(&self, x: i32, y: i32) {
        self.clicked(x, y);
    }

    fn context_menu(&self, x: i32, y: i32) {
        self.clicked(x, y);
    }

    fn scroll(&self, _delta: i32, _orientation: &str) {}

    #[zbus(signal)]
    async fn new_tool_tip(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

/// The icon at the sizes trays use, largest first.
fn pixmaps(icon: &Icon) -> Vec<Pixmap> {
    [64u32, 48, 32, 24, 22, 16]
        .into_iter()
        .map(|size| {
            // IconPixmap wants straight alpha.
            let bytes = icon.scaled_argb(size).iter().flat_map(|px| unpremultiply(*px).to_be_bytes()).collect();
            (size as i32, size as i32, bytes)
        })
        .collect()
}

/// Is there a StatusNotifierWatcher (a tray) on the session bus?
pub fn watcher_running() -> bool {
    let check = || -> Result<bool> {
        let conn = Connection::session()?;
        Ok(DBusProxy::new(&conn)?.name_has_owner(BusName::try_from(WATCHER)?)?)
    };
    check().unwrap_or(false)
}

pub struct Sni {
    conn: Connection,
    events: Sender<TrayEvent>,
}

impl Sni {
    pub fn start(icon: &Icon, tooltip: &str, events: Sender<TrayEvent>) -> Result<Sni> {
        let conn = Connection::session()?;
        let name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
        let display = Display::open().ok().map(Mutex::new);
        let item = Item { pixmaps: pixmaps(icon), tooltip: tooltip.to_string(), events: events.clone(), display };
        conn.object_server().at(PATH, item)?;
        conn.request_name(name.as_str())?;
        register(&conn, &name)?;
        let _ = events.send(TrayEvent::Shown(true));
        Ok(Sni { conn, events })
    }

    /// Register again whenever the watcher restarts (a panel restart, the extension turned off
    /// and on). Blocks for as long as the connection lives.
    pub fn run(self) {
        let name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
        let Ok(proxy) = DBusProxy::new(&self.conn) else { return };
        let Ok(changes) = proxy.receive_name_owner_changed_with_args(&[(0, WATCHER)]) else { return };
        for change in changes {
            let Ok(args) = change.args() else { continue };
            // The watcher went away (no tray until it's back), or a new one came.
            let shown = args.new_owner().is_some()
                && register(&self.conn, &name)
                    .inspect_err(|e| tracing::debug!("couldn't register the tray icon again: {e}"))
                    .is_ok();
            let _ = self.events.send(TrayEvent::Shown(shown));
        }
    }

    pub fn handle(&self) -> SniHandle {
        SniHandle { conn: self.conn.clone() }
    }
}

fn register(conn: &Connection, name: &str) -> Result<()> {
    conn.call_method(Some(WATCHER), "/StatusNotifierWatcher", Some(WATCHER), "RegisterStatusNotifierItem", &(name,))?;
    tracing::debug!("registered the tray icon as {name}");
    Ok(())
}

/// For changing the tooltip from another thread.
#[derive(Clone)]
pub struct SniHandle {
    conn: Connection,
}

impl SniHandle {
    pub fn set_tooltip(&self, text: &str) {
        let Ok(iface) = self.conn.object_server().interface::<_, Item>(PATH) else { return };
        iface.get_mut().tooltip = text.to_string();
        let _ = futures_lite::future::block_on(Item::new_tool_tip(iface.signal_emitter()));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn unpremultiplies() {
        assert_eq!(super::unpremultiply(0xff12_3456), 0xff12_3456);
        assert_eq!(super::unpremultiply(0x8040_2000), 0x8080_4000);
        assert_eq!(super::unpremultiply(0), 0);
    }
}
