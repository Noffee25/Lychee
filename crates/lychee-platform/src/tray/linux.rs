//! Picks the Linux tray icon: XEmbed on GNOME, a StatusNotifierItem elsewhere.
//!
//! On GNOME (with the AppIndicator extension) a click on a StatusNotifierItem opens a menu GNOME
//! draws itself, and only a double click reaches the app; its legacy XEmbed tray hands the click
//! and the icon's position to the app, so the drop-down can open under the icon. KDE and most other
//! panels speak StatusNotifierItem natively and call Activate on a single click.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::Sender;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::ConnectionExt as _;

use super::sni::{self, Sni, SniHandle};
use super::x11::Display;
use super::xembed::XEmbed;
use super::{Icon, TrayEvent};

#[derive(Default)]
struct Shared {
    /// Set once the StatusNotifierItem is up.
    sni: Mutex<Option<SniHandle>>,
    /// The tooltip to give the StatusNotifierItem when it comes up.
    tooltip: Mutex<String>,
    /// The XEmbed icon's window and connection, to remove the icon.
    xembed_window: Arc<AtomicU32>,
    xembed_display: Mutex<Option<Arc<Display>>>,
}

pub struct Tray {
    shared: Arc<Shared>,
}

impl Tray {
    pub fn start(icon: Icon, tooltip: &str, events: Sender<TrayEvent>) -> Option<Tray> {
        // The drop-down is placed by the app, which only X11 (XWayland) allows.
        std::env::var_os("DISPLAY")?;
        let shared = Arc::new(Shared::default());
        *shared.tooltip.lock().ok()? = tooltip.to_string();
        let thread_shared = shared.clone();
        std::thread::Builder::new()
            .name("lychee-tray".into())
            .spawn(move || run(icon, events, &thread_shared))
            .ok()?;
        Some(Tray { shared })
    }

    pub fn set_tooltip(&self, text: &str) {
        if let Ok(mut tooltip) = self.shared.tooltip.lock() {
            *tooltip = text.to_string();
        }
        let handle = self.shared.sni.lock().ok().and_then(|h| h.clone());
        if let Some(handle) = handle {
            handle.set_tooltip(text);
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // Destroying the window takes the icon out of the tray (and ends the XEmbed thread).
        let window = self.shared.xembed_window.load(Ordering::Relaxed);
        if let Some(display) = self.shared.xembed_display.lock().ok().and_then(|d| d.clone()) {
            if window != 0 {
                let _ = display.conn.destroy_window(window);
                let _ = display.conn.flush();
            }
        }
    }
}

fn gnome() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.split(':').any(|d| d.eq_ignore_ascii_case("gnome")))
}

fn run(icon: Icon, events: Sender<TrayEvent>, shared: &Shared) {
    let xembed = |wait: Option<Duration>| -> Option<XEmbed> {
        let mut x = match XEmbed::new(icon.clone(), events.clone(), shared.xembed_window.clone()) {
            Ok(x) => x,
            Err(e) => {
                tracing::warn!("no X11 tray icon: {e}");
                return None;
            }
        };
        if let Ok(mut d) = shared.xembed_display.lock() {
            *d = Some(x.display());
        }
        match x.wait_for_tray(wait) {
            Ok(true) => Some(x),
            Ok(false) => None,
            Err(e) => {
                tracing::warn!("no X11 tray icon: {e}");
                None
            }
        }
    };
    let run_xembed = |x: XEmbed| {
        if let Err(e) = x.run() {
            tracing::debug!("the X11 tray icon stopped: {e}");
        }
    };
    // False if it couldn't register.
    let run_sni = || {
        let tooltip = shared.tooltip.lock().map(|t| t.clone()).unwrap_or_default();
        match Sni::start(&icon, &tooltip, events.clone()) {
            Ok(item) => {
                if let Ok(mut h) = shared.sni.lock() {
                    *h = Some(item.handle());
                }
                item.run();
                true
            }
            Err(e) => {
                tracing::warn!("no StatusNotifierItem: {e}");
                false
            }
        }
    };

    if gnome() {
        // GNOME Shell starts XWayland on demand, and its tray only once XWayland is up.
        if let Some(x) = xembed(Some(Duration::from_secs(4))) {
            return run_xembed(x);
        }
        if sni::watcher_running() {
            tracing::info!("GNOME's legacy tray is off; the tray icon opens the player on a double click");
            if run_sni() {
                return;
            }
        }
    } else if sni::watcher_running() && run_sni() {
        return;
    }
    // No tray (on GNOME: the AppIndicator extension is off). An X11 one may still come: Xfce's,
    // MATE's, KDE's proxy, or GNOME's once the extension is turned on.
    tracing::info!("no system tray to put the icon in yet");
    let _ = events.send(TrayEvent::Shown(false));
    if let Some(x) = xembed(None) {
        run_xembed(x);
    }
}
