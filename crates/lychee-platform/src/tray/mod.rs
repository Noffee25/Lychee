//! Lychee's icon in the system tray: GNOME's top bar (with the AppIndicator extension), KDE's
//! system tray and other Linux panels, the macOS menu bar and the Windows notification area.
//!
//! The icon only reports clicks, with where it sits on screen, so the app can open its drop-down
//! player right next to it ([`place`]), and whether it is in a tray at all ([`TrayEvent::Shown`]).
//!
//! * Linux: an XEmbed tray icon on GNOME, where a click on a StatusNotifierItem only opens a menu
//!   GNOME draws itself, while the legacy tray hands the click and the icon's position to the app.
//!   Elsewhere a StatusNotifierItem (KDE, wlroots bars and most current panels); see `linux.rs`.
//!   Both talk to X11 (XWayland on Wayland sessions), because the drop-down has to be placed by
//!   the app, which only X11 allows.
//! * Windows: a notification area icon (`Shell_NotifyIconW`) run by its own thread.
//! * macOS: an `NSStatusItem` on the main thread.

use crossbeam_channel::Sender;

#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
mod sni;
#[cfg(windows)]
mod win;
#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
pub mod x11;
#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
mod xembed;

/// A rectangle on screen, with the origin at the top-left of the screen (the primary one on
/// macOS) and y growing downwards: physical pixels on Linux and Windows, points on macOS.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> Rect {
        Rect { x, y, width, height }
    }

    pub fn right(&self) -> i32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.height
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    /// The part of `self` inside `other`, if any.
    pub fn intersect(&self, other: &Rect) -> Option<Rect> {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let (right, bottom) = (self.right().min(other.right()), self.bottom().min(other.bottom()));
        (right > x && bottom > y).then(|| Rect::new(x, y, right - x, bottom - y))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrayEvent {
    /// The icon was clicked. `icon` is where it is, `area` the usable part of its screen (without
    /// the top bar, menu bar or taskbar), and `scale` how many of their units a logical pixel is.
    Clicked { icon: Rect, area: Rect, scale: f64 },
    /// macOS: a click in another app while [`TrayIcon::watch_outside_clicks`] is on.
    ClickedOutside,
    /// A tray took the icon (`true`), or there is no tray to show it in (`false`): none was found,
    /// or the one it was in went away. On Linux a tray that comes later still gets the icon.
    Shown(bool),
}

/// A square RGBA image with straight (not premultiplied) alpha. The backends scale it to the
/// size the tray asks for. On macOS it should be a template: black, with the shape in the alpha.
#[derive(Clone, Debug)]
pub struct Icon {
    pub size: u32,
    pub rgba: Vec<u8>,
}

impl Icon {
    /// The image at `size` × `size`, premultiplied, as ARGB words (`0xAARRGGBB`). Each output
    /// pixel averages the source pixels it covers, which keeps a big logo crisp at 16 px.
    pub fn scaled_argb(&self, size: u32) -> Vec<u32> {
        let (src, n) = (self.size.max(1) as usize, size.max(1) as usize);
        let mut out = Vec::with_capacity(n * n);
        for oy in 0..n {
            let (y0, y1) = (oy * src / n, ((oy + 1) * src / n).max(oy * src / n + 1).min(src));
            for ox in 0..n {
                let (x0, x1) = (ox * src / n, ((ox + 1) * src / n).max(ox * src / n + 1).min(src));
                let mut sum = [0u64; 4];
                for y in y0..y1 {
                    for x in x0..x1 {
                        let i = (y * src + x) * 4;
                        let Some(p) = self.rgba.get(i..i + 4) else { continue };
                        let a = u64::from(p[3]);
                        sum[0] += u64::from(p[0]) * a;
                        sum[1] += u64::from(p[1]) * a;
                        sum[2] += u64::from(p[2]) * a;
                        sum[3] += a;
                    }
                }
                let count = ((y1 - y0) * (x1 - x0)) as u64;
                let a = sum[3] / count;
                // Premultiplied: colour × alpha / 255, averaged.
                let c = |s: u64| ((s / 255 / count).min(a)) as u32;
                out.push(((a as u32) << 24) | (c(sum[0]) << 16) | (c(sum[1]) << 8) | c(sum[2]));
            }
        }
        out
    }
}

/// A premultiplied ARGB word with straight alpha instead (what StatusNotifierItem and Windows want).
#[cfg(not(any(target_os = "macos", target_os = "android")))]
fn unpremultiply(px: u32) -> u32 {
    let a = px >> 24;
    if a == 0 {
        return 0;
    }
    let channel = |shift: u32| ((((px >> shift) & 0xff) * 255 + a / 2) / a).min(255) << shift;
    (a << 24) | channel(16) | channel(8) | channel(0)
}

/// The icon in the tray. Dropping it removes it.
pub struct TrayIcon {
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
    backend: linux::Tray,
    #[cfg(windows)]
    backend: win::Tray,
    #[cfg(target_os = "macos")]
    backend: macos::Tray,
}

impl TrayIcon {
    /// Put the icon in the tray. Clicks arrive on `events`, and [`TrayEvent::Shown`] once it is
    /// known whether a tray took it. Returns `None` where there is no tray to use (on Linux, no X
    /// display).
    #[allow(unused_variables)]
    pub fn new(icon: Icon, tooltip: &str, events: Sender<TrayEvent>) -> Option<TrayIcon> {
        #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
        {
            return linux::Tray::start(icon, tooltip, events).map(|backend| TrayIcon { backend });
        }
        #[cfg(windows)]
        {
            return win::Tray::start(icon, tooltip, events).map(|backend| TrayIcon { backend });
        }
        #[cfg(target_os = "macos")]
        {
            return macos::Tray::start(icon, tooltip, events).map(|backend| TrayIcon { backend });
        }
        #[allow(unreachable_code)]
        None
    }

    /// The text shown when the pointer rests on the icon (where the tray shows one).
    #[allow(unused_variables)]
    pub fn set_tooltip(&self, text: &str) {
        #[cfg(any(windows, all(unix, not(target_os = "android"))))]
        self.backend.set_tooltip(text);
    }

    /// macOS: report clicks in other apps ([`TrayEvent::ClickedOutside`]) while the drop-down is
    /// open. Lychee doesn't take the focus from the app in front when the drop-down opens, so it
    /// can't rely on losing it. Elsewhere this does nothing.
    #[allow(unused_variables)]
    pub fn watch_outside_clicks(&self, on: bool) {
        #[cfg(target_os = "macos")]
        self.backend.watch_outside_clicks(on);
    }
}

/// Where a `width` × `height` drop-down goes for an icon at `icon` whose screen's usable part is
/// `area`: just below the icon in a top bar, just above it in a bottom taskbar, centred on it and
/// kept `gap` inside `area`. Returns the drop-down's top-left corner.
pub fn place(icon: Rect, area: Rect, width: i32, height: i32, gap: i32) -> (i32, i32) {
    let centre_y = icon.y + icon.height / 2;
    let y = if centre_y < area.y + area.height / 2 {
        // A top bar: below whichever ends lower, the icon or the bar.
        icon.bottom().max(area.y) + gap
    } else {
        icon.y.min(area.bottom()) - gap - height
    };
    let x = icon.x + icon.width / 2 - width / 2;
    let x = x.min(area.right() - gap - width).max(area.x + gap);
    let y = y.min(area.bottom() - height).max(area.y);
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_down_from_a_top_bar() {
        // GNOME: a 16 px icon in a 32 px bar, 2560 px wide screen.
        let area = Rect::new(0, 32, 2560, 1408);
        let (x, y) = place(Rect::new(2300, 8, 16, 16), area, 340, 180, 6);
        assert_eq!((x, y), (2308 - 170, 38));
        // Near the right edge it stays on screen.
        let (x, _) = place(Rect::new(2540, 8, 16, 16), area, 340, 180, 6);
        assert_eq!(x, 2560 - 6 - 340);
    }

    #[test]
    fn opens_upwards_from_a_bottom_taskbar() {
        // Windows: a 1920×1080 screen with a 48 px taskbar.
        let area = Rect::new(0, 0, 1920, 1032);
        let (x, y) = place(Rect::new(1700, 1040, 24, 32), area, 340, 180, 12);
        assert_eq!((x, y), (1712 - 170, 1032 - 12 - 180));
    }

    #[test]
    fn second_monitor_and_tiny_areas() {
        // A bar on a monitor to the right of the primary one.
        let area = Rect::new(2560, 32, 1920, 1048);
        let (x, y) = place(Rect::new(2570, 8, 16, 16), area, 340, 180, 6);
        assert_eq!((x, y), (2566, 38));
        // An area smaller than the drop-down: keep its top-left corner on screen.
        let (x, y) = place(Rect::new(10, 10, 16, 16), Rect::new(0, 0, 200, 100), 340, 180, 6);
        assert_eq!((x, y), (6, 0));
    }

    #[test]
    fn scales_icons_down_with_premultiplied_averages() {
        // 2×2: opaque red, transparent, opaque white, transparent → 1×1 half-transparent pink.
        let icon = Icon { size: 2, rgba: vec![255, 0, 0, 255, 0, 0, 0, 0, 255, 255, 255, 255, 9, 9, 9, 0] };
        let px = icon.scaled_argb(1)[0];
        assert_eq!(px >> 24, 127);
        assert_eq!((px >> 16) & 0xff, 127);
        assert_eq!((px >> 8) & 0xff, 63);
        assert_eq!(px & 0xff, 63);
        assert_eq!(icon.scaled_argb(4).len(), 16);
    }

    #[test]
    fn rects() {
        let a = Rect::new(0, 0, 10, 10);
        assert!(a.contains(9, 9) && !a.contains(10, 0));
        assert_eq!(a.intersect(&Rect::new(5, 5, 10, 10)), Some(Rect::new(5, 5, 5, 5)));
        assert_eq!(a.intersect(&Rect::new(10, 0, 5, 5)), None);
    }
}
