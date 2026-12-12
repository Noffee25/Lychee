//! Lychee's icon in the tray (GNOME's top bar and other Linux panels, the macOS menu bar, the
//! Windows notification area) and the drop-down player it opens.
//!
//! * Linux: a helper process (`lychee --tray`) on X11 (XWayland in a Wayland session) owns the icon
//!   and the drop-down, because only X11 lets an app put a window under the icon. It talks to the
//!   player like the mini player helper does (`mini.rs`): state as JSON lines down, words back up.
//! * Windows and macOS: the icon (`lychee_platform::tray`) and the drop-down live in this process.
//!
//! The drop-down closes when it loses the focus, on Esc, on another click on the icon, and on
//! macOS (where opening it doesn't take the focus from the app in front) on a click elsewhere.
//!
//! Android has none: the playback notification takes its place.

#![cfg_attr(target_os = "android", allow(dead_code))]

use std::time::Duration;

use lychee_platform::tray::{Icon, Rect};

use crate::mini::MiniState;

/// Space between the drop-down and the bar or taskbar, in logical pixels.
#[cfg(not(windows))]
const GAP: f32 = 6.0;
#[cfg(windows)]
const GAP: f32 = 12.0;

/// A click on the icon this soon after the drop-down lost the focus was the click that took it
/// (the icon is outside the drop-down): it closes the drop-down rather than opening it again.
const REOPEN_GUARD: Duration = Duration::from_millis(350);

/// The logo for the tray, as RGBA.
pub fn icon() -> Option<Icon> {
    #[cfg(target_os = "macos")]
    let png: &[u8] = include_bytes!("../../../assets/macos/menu-bar.png");
    #[cfg(not(target_os = "macos"))]
    let png: &[u8] = include_bytes!("../../../assets/icons/lychee-256.png");
    let image = image::load_from_memory(png).ok()?.to_rgba8();
    let size = image.width().min(image.height());
    Some(Icon { size, rgba: image.into_raw() })
}

/// Where the drop-down's window goes (its top-left corner, in the units of `icon` and `area`)
/// for a `popup` whose logical size is `width` × `height` plus `shadow` around it.
fn popup_origin(icon: Rect, area: Rect, scale: f64, width: f32, height: f32, shadow: f32) -> (i32, i32) {
    let px = |v: f32| (f64::from(v) * scale).round() as i32;
    let (card_w, card_h) = (px(width - 2.0 * shadow), px(height - 2.0 * shadow));
    let (x, y) = lychee_platform::tray::place(icon, area, card_w, card_h, px(GAP));
    (x - px(shadow), y - px(shadow))
}

/// The tooltip: what is playing.
pub fn tooltip(state: &MiniState) -> String {
    match (state.has_track, state.artist.is_empty()) {
        (false, _) => "Lychee".into(),
        (true, true) => state.title.clone(),
        (true, false) => format!("{} – {}", state.title, state.artist),
    }
}

/// What the helper tells the player (Linux): what the drop-down asks for, and whether the icon
/// is in a tray.
#[cfg(any(test, all(unix, not(any(target_os = "macos", target_os = "android")))))]
#[derive(Debug, PartialEq)]
pub enum TrayCommand {
    TogglePlay,
    Next,
    Previous,
    Seek(f32),
    /// Bring the main window to the front, with an activation token on Wayland.
    OpenMain(Option<String>),
    Quit,
    /// A tray has the icon (`true`), or there is no tray to show it in.
    Shown(bool),
}

#[cfg(any(test, all(unix, not(any(target_os = "macos", target_os = "android")))))]
impl TrayCommand {
    /// The helper's words: `toggle-play`, `next`, `previous`, `seek 0.5`, `open-main [TOKEN]`,
    /// `quit`, `shown`, `no-tray`.
    pub fn parse(line: &str) -> Option<TrayCommand> {
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        Some(match word {
            "toggle-play" => TrayCommand::TogglePlay,
            "next" => TrayCommand::Next,
            "previous" => TrayCommand::Previous,
            "seek" => TrayCommand::Seek(rest.trim().parse().ok()?),
            "open-main" => TrayCommand::OpenMain(Some(rest.trim()).filter(|t| !t.is_empty()).map(String::from)),
            "quit" => TrayCommand::Quit,
            "shown" => TrayCommand::Shown(true),
            "no-tray" => TrayCommand::Shown(false),
            _ => return None,
        })
    }

    fn word(&self) -> String {
        match self {
            TrayCommand::TogglePlay => "toggle-play".into(),
            TrayCommand::Next => "next".into(),
            TrayCommand::Previous => "previous".into(),
            TrayCommand::Seek(f) => format!("seek {f}"),
            TrayCommand::OpenMain(token) => format!("open-main {}", token.as_deref().unwrap_or("")).trim_end().to_string(),
            TrayCommand::Quit => "quit".into(),
            TrayCommand::Shown(true) => "shown".into(),
            TrayCommand::Shown(false) => "no-tray".into(),
        }
    }
}

// -------------------------------------------------------------------------------------------
// Linux: the helper process

#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
pub use linux::*;

#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
mod linux {
    use std::cell::RefCell;
    use std::io::BufRead;
    use std::time::Instant;

    use lychee_platform::tray::x11::Display;
    use lychee_platform::tray::{TrayEvent, TrayIcon};
    use slint::ComponentHandle;

    use super::{REOPEN_GUARD, TrayCommand, popup_origin, tooltip};
    use crate::images::Size;
    use crate::mini::{self, External, HelperEvent, MiniState, say};
    use crate::{Actions, TrayWindow};

    /// The tray as the player sees it: the helper process.
    #[derive(Default)]
    pub struct Tray {
        helper: Option<External>,
        args: Vec<&'static str>,
        /// Restarts after the helper quit on its own.
        restarts: u32,
        /// Whether a tray has the icon; `None` until the helper says.
        shown: Option<bool>,
    }

    impl Tray {
        /// Start the helper. Needs an X display (XWayland on Wayland). `wayland`: the main window
        /// is a Wayland one, which the drop-down can only bring to the front with a token.
        pub fn start(&mut self, wayland: bool) {
            self.restarts = 0;
            self.shown = None;
            if std::env::var_os("DISPLAY").is_none() || std::env::var("LYCHEE_TRAY").is_ok_and(|v| v == "0") {
                self.shown = Some(false);
                return;
            }
            self.args = if wayland { vec!["--tray", "--tokens"] } else { vec!["--tray"] };
            match External::spawn(&self.args) {
                Ok(helper) => self.helper = Some(helper),
                Err(e) => {
                    tracing::warn!("could not start the tray icon: {e}");
                    self.shown = Some(false);
                }
            }
        }

        pub fn stop(&mut self) {
            self.helper = None;
            self.shown = None;
        }

        /// What the drop-down asked for since the last call.
        pub fn poll(&mut self) -> Vec<TrayCommand> {
            let mut commands = Vec::new();
            let events = self.helper.as_ref().map(External::poll).unwrap_or_default();
            for event in events {
                match event {
                    HelperEvent::Ready => {
                        if let Some(h) = &mut self.helper {
                            h.ready = true;
                        }
                    }
                    HelperEvent::Said(line) => match TrayCommand::parse(&line) {
                        Some(TrayCommand::Shown(shown)) => self.shown = Some(shown),
                        Some(command) => commands.push(command),
                        None => {}
                    },
                    HelperEvent::Exited => {
                        // A crash or a lost X connection: try again a few times. One that never
                        // got going (no X server) stays gone.
                        let Some(old) = self.helper.take() else { continue };
                        self.shown = Some(false);
                        if old.ready && self.restarts < 3 {
                            self.restarts += 1;
                            tracing::warn!("the tray icon quit; starting it again");
                            match old.respawn(&self.args) {
                                Ok(helper) => {
                                    self.helper = Some(helper);
                                    self.shown = None;
                                }
                                Err(e) => tracing::warn!("could not start the tray icon: {e}"),
                            }
                        }
                    }
                }
            }
            commands
        }

        /// Whether a tray shows the icon: `None` while that isn't known yet, or while it's off.
        pub fn shown(&self) -> Option<bool> {
            self.shown
        }

        /// Keep the helper up to date (only what changed is sent).
        pub fn sync(&mut self, state: &MiniState) {
            if let Some(helper) = &mut self.helper {
                helper.send(state);
            }
        }

        pub fn running(&self) -> bool {
            self.helper.is_some()
        }
    }

    // ---------------------------------------------------------------------------------------
    // Helper side

    struct Helper {
        /// The drop-down has had the focus since it opened.
        focused: bool,
        /// When the drop-down last closed because it lost the focus.
        hidden_at: Option<Instant>,
        /// For placing the drop-down and making activation tokens (its own connection: the
        /// icon's thread waits on the other one).
        display: Option<Display>,
        icon: Option<TrayIcon>,
        tooltip: String,
    }

    thread_local! {
        static HELPER: RefCell<Helper> = const {
            RefCell::new(Helper { focused: false, hidden_at: None, display: None, icon: None, tooltip: String::new() })
        };
    }

    /// Entry point of `lychee --tray [--tokens]`.
    pub fn run_helper() -> anyhow::Result<()> {
        // The main window is a Wayland one: "open-main" carries an activation token.
        let tokens = std::env::args().any(|a| a == "--tokens");
        mini::select_x11_backend()?;
        let popup = TrayWindow::new()?;
        popup.set_shadow_room(16.0);
        popup.set_rounded(true);
        let actions = popup.global::<Actions>();
        actions.on_toggle_play(|| say(&TrayCommand::TogglePlay.word()));
        actions.on_next(|| say(&TrayCommand::Next.word()));
        actions.on_previous(|| say(&TrayCommand::Previous.word()));
        actions.on_seek(|f| say(&TrayCommand::Seek(f).word()));
        {
            let weak = popup.as_weak();
            actions.on_open_main(move || {
                let Some(popup) = weak.upgrade() else { return };
                hide(&popup, false);
                // GNOME takes a fresh X11 startup id as the token that lets the Wayland main
                // window come to the front (it is the one that ends the startup sequence).
                let token = tokens
                    .then(|| HELPER.with(|h| h.borrow().display.as_ref().and_then(|d| d.startup_id().ok())))
                    .flatten();
                say(&TrayCommand::OpenMain(token).word());
            });
        }
        {
            let weak = popup.as_weak();
            actions.on_quit(move || {
                if let Some(popup) = weak.upgrade() {
                    hide(&popup, false);
                }
                say(&TrayCommand::Quit.word());
            });
        }
        {
            let weak = popup.as_weak();
            popup.on_scale_factor_changed(move || {
                if let Some(popup) = weak.upgrade() {
                    mini::rescale_cover(&popup, Size::DROP_DOWN);
                }
            });
        }
        {
            let weak = popup.as_weak();
            popup.on_dismiss(move || {
                if let Some(popup) = weak.upgrade() {
                    hide(&popup, false);
                }
            });
        }
        {
            let weak = popup.as_weak();
            popup.window().on_close_requested(move || {
                if let Some(popup) = weak.upgrade() {
                    hide(&popup, false);
                }
                slint::CloseRequestResponse::KeepWindowShown
            });
        }
        {
            use slint::winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent};
            let weak = popup.as_weak();
            // winit follows the focus with a move to where the pointer is, but Xwayland only knows
            // that from the last time the pointer was over an X11 window: often the button clicked
            // the last time, which would look hovered. The pointer is on the tray icon.
            let skip_move = std::cell::Cell::new(false);
            popup.window().on_winit_window_event(move |_, event| {
                match event {
                    WindowEvent::Focused(true) => {
                        HELPER.with(|h| h.borrow_mut().focused = true);
                        skip_move.set(true);
                    }
                    WindowEvent::CursorMoved { .. } if skip_move.replace(false) => return EventResult::PreventDefault,
                    // winit also says "not focused" when the window maps, before the focus comes.
                    WindowEvent::Focused(false) if HELPER.with(|h| std::mem::take(&mut h.borrow_mut().focused)) => {
                        if let Some(popup) = weak.upgrade() {
                            hide(&popup, true);
                        }
                    }
                    _ => {}
                }
                EventResult::Propagate
            });
        }

        let (events_tx, events_rx) = crossbeam_channel::unbounded();
        let icon = super::icon().and_then(|icon| TrayIcon::new(icon, "Lychee", events_tx));
        if icon.is_none() {
            anyhow::bail!("no tray to put the icon in");
        }
        HELPER.with(|h| {
            let mut h = h.borrow_mut();
            h.icon = icon;
            h.display = Display::open().ok();
        });
        {
            let weak = popup.as_weak();
            std::thread::Builder::new().name("lychee-tray-clicks".into()).spawn(move || {
                for event in events_rx {
                    match event {
                        // The player only closes to the tray while there is one.
                        TrayEvent::Shown(shown) => say(&TrayCommand::Shown(shown).word()),
                        event => {
                            let _ = weak.upgrade_in_event_loop(move |popup| clicked(&popup, event));
                        }
                    }
                }
            })?;
        }
        {
            let weak = popup.as_weak();
            std::thread::Builder::new().name("lychee-tray-state".into()).spawn(move || {
                for line in std::io::stdin().lock().lines() {
                    let Ok(line) = line else { break };
                    let Ok(state) = serde_json::from_str::<MiniState>(&line) else { continue };
                    let _ = weak.upgrade_in_event_loop(move |popup| update(&popup, state));
                }
                // The player went away: so does its icon.
                let _ = slint::invoke_from_event_loop(|| {
                    let _ = slint::quit_event_loop();
                });
            })?;
        }
        say("ready");
        slint::run_event_loop_until_quit()?;
        Ok(())
    }

    fn update(popup: &TrayWindow, state: MiniState) {
        let text = tooltip(&state);
        HELPER.with(|h| {
            let mut h = h.borrow_mut();
            if h.tooltip != text {
                if let Some(icon) = &h.icon {
                    icon.set_tooltip(&text);
                }
                h.tooltip = text;
            }
        });
        mini::apply(popup, &state, Size::DROP_DOWN);
    }

    fn clicked(popup: &TrayWindow, event: TrayEvent) {
        let TrayEvent::Clicked { icon, area, scale: _ } = event else { return };
        if popup.window().is_visible() {
            hide(popup, false);
            return;
        }
        if HELPER.with(|h| h.borrow().hidden_at.is_some_and(|t| t.elapsed() < REOPEN_GUARD)) {
            return;
        }
        let scale = f64::from(popup.window().scale_factor());
        let (x, y) =
            popup_origin(icon, area, scale, popup.get_full_width(), popup.get_full_height(), popup.get_shadow_room());
        tracing::debug!("the drop-down opens at {x},{y}");
        popup.window().set_position(slint::PhysicalPosition::new(x, y));
        // Slint made the X window when the helper started; tell the window manager where it goes.
        let shadow = (f64::from(popup.get_shadow_room()) * scale).round() as u32;
        HELPER.with(|h| {
            let mut h = h.borrow_mut();
            h.focused = false;
            if let (Some(d), Some(window)) = (&h.display, x11_window(popup)) {
                if let Err(e) = d.prepare_drop_down(window, x, y, shadow) {
                    tracing::debug!("couldn't place the drop-down: {e}");
                }
            }
        });
        if let Err(e) = popup.show() {
            tracing::warn!("could not open the drop-down: {e}");
        }
    }

    fn hide(popup: &TrayWindow, lost_focus: bool) {
        if !popup.window().is_visible() {
            return;
        }
        tracing::debug!("the drop-down closes{}", if lost_focus { " (it lost the focus)" } else { "" });
        // Hidden while the pointer is over it, it would never hear that the pointer left.
        popup.window().dispatch_event(slint::platform::WindowEvent::PointerExited);
        let _ = popup.hide();
        HELPER.with(|h| h.borrow_mut().hidden_at = lost_focus.then(Instant::now));
    }

    fn x11_window(popup: &TrayWindow) -> Option<u32> {
        use slint::winit_030::WinitWindowAccessor;
        use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        popup.window().with_winit_window(|w| match w.window_handle().ok()?.as_raw() {
            RawWindowHandle::Xlib(h) => u32::try_from(h.window).ok(),
            RawWindowHandle::Xcb(h) => Some(h.window.get()),
            _ => None,
        })?
    }
}

// -------------------------------------------------------------------------------------------
// Android: no tray; the playback notification does its job (see `lychee_platform::android`).

#[cfg(target_os = "android")]
pub use none::*;

#[cfg(target_os = "android")]
mod none {
    use crate::mini::MiniState;

    #[derive(Default)]
    pub struct Tray;

    impl Tray {
        pub fn start(&mut self, _wayland: bool) {}

        pub fn stop(&mut self) {}

        /// Never says either way, so Settings don't report a missing tray.
        pub fn shown(&self) -> Option<bool> {
            None
        }

        pub fn running(&self) -> bool {
            false
        }

        pub fn sync(&mut self, _state: &MiniState) {}
    }
}

// -------------------------------------------------------------------------------------------
// Windows and macOS: in this process

#[cfg(any(windows, target_os = "macos"))]
pub use inprocess::*;

#[cfg(any(windows, target_os = "macos"))]
mod inprocess {
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use crossbeam_channel::Receiver;
    use lychee_platform::tray::{TrayEvent, TrayIcon};
    use slint::ComponentHandle;
    use slint::winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent};

    use super::{REOPEN_GUARD, popup_origin};
    use crate::TrayWindow;
    use crate::mini::MiniState;

    /// How long the main window must keep the focus it got before the drop-down closes.
    const FOCUS_SETTLE: Duration = Duration::from_millis(100);

    #[derive(Default)]
    pub struct Tray {
        icon: Option<TrayIcon>,
        events: Option<Receiver<TrayEvent>>,
        pub popup: Option<TrayWindow>,
        hidden_at: Option<Instant>,
        main_focused_at: Option<Instant>,
        tooltip: String,
        /// Whether the notification area or menu bar has the icon; `None` until it says.
        shown: Option<bool>,
    }

    impl Tray {
        pub fn start(&mut self, _wayland: bool) {
            let (tx, rx) = crossbeam_channel::unbounded();
            self.icon = super::icon().and_then(|icon| TrayIcon::new(icon, "Lychee", tx));
            self.events = self.icon.is_some().then_some(rx);
            self.shown = if self.icon.is_some() { None } else { Some(false) };
            self.tooltip.clear();
        }

        pub fn stop(&mut self) {
            self.hide(false);
            self.icon = None;
            self.events = None;
            self.popup = None;
            self.shown = None;
        }

        /// Clicks on the icon since the last call. (Whether it is shown is kept for [`Tray::shown`].)
        pub fn clicks(&mut self) -> Vec<TrayEvent> {
            let events: Vec<TrayEvent> = self.events.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
            let mut clicks = Vec::new();
            for event in events {
                match event {
                    TrayEvent::Shown(shown) => self.shown = Some(shown),
                    click => clicks.push(click),
                }
            }
            clicks
        }

        /// Whether the icon is shown: `None` while that isn't known yet, or while it's off.
        pub fn shown(&self) -> Option<bool> {
            self.shown
        }

        pub fn sync(&mut self, state: &MiniState) {
            let text = super::tooltip(state);
            if text != self.tooltip {
                if let Some(icon) = &self.icon {
                    icon.set_tooltip(&text);
                }
                self.tooltip = text;
            }
        }

        pub fn running(&self) -> bool {
            self.icon.is_some()
        }

        pub fn is_open(&self) -> bool {
            self.popup.as_ref().is_some_and(|p| p.window().is_visible())
        }

        /// The click toggles the drop-down. Returns true if it should open now (the caller makes
        /// the window, brings it up to date and calls [`Tray::show`]).
        pub fn wants_open(&mut self) -> bool {
            if self.is_open() {
                self.hide(false);
                return false;
            }
            !self.hidden_at.is_some_and(|t| t.elapsed() < REOPEN_GUARD)
        }

        pub fn show(&mut self, event: TrayEvent) {
            let TrayEvent::Clicked { icon, area, scale } = event else { return };
            let Some(popup) = &self.popup else { return };
            let (x, y) =
                popup_origin(icon, area, scale, popup.get_full_width(), popup.get_full_height(), popup.get_shadow_room());
            #[cfg(target_os = "macos")]
            popup.window().set_position(slint::LogicalPosition::new(x as f32, y as f32));
            #[cfg(windows)]
            popup.window().set_position(slint::PhysicalPosition::new(x, y));
            if let Err(e) = popup.show() {
                tracing::warn!("could not open the drop-down: {e}");
                return;
            }
            // The first time, the window is only made on the next turn of the event loop, and
            // `new_popup` sets it up; afterwards it is set up again here.
            #[cfg(windows)]
            popup.window().with_winit_window(|w| {
                set_up(w);
                // Explorer lets the app whose icon was clicked take the foreground.
                w.focus_window();
            });
            // macOS: the app in front keeps the focus, so watch for clicks outside instead.
            if let Some(icon) = &self.icon {
                icon.watch_outside_clicks(true);
            }
        }

        pub fn hide(&mut self, lost_focus: bool) {
            if let Some(icon) = &self.icon {
                icon.watch_outside_clicks(false);
            }
            let Some(popup) = self.popup.as_ref().filter(|p| p.window().is_visible()) else { return };
            popup.window().dispatch_event(slint::platform::WindowEvent::PointerExited);
            let _ = popup.hide();
            self.hidden_at = lost_focus.then(Instant::now);
            self.main_focused_at = None;
        }

        /// The main window got the focus: the drop-down closes if it keeps it. (On macOS a click
        /// on the drop-down while another app is in front activates Lychee, and AppKit may hand
        /// the main window the focus for a moment first.)
        pub fn main_focused(&mut self) {
            if self.is_open() {
                self.main_focused_at = Some(Instant::now());
            }
        }

        /// True once, a moment after [`Tray::main_focused`]: time to look where the focus is.
        pub fn focus_check_due(&mut self) -> bool {
            let due = self.main_focused_at.is_some_and(|t| t.elapsed() >= FOCUS_SETTLE);
            if due {
                self.main_focused_at = None;
            }
            due
        }
    }

    /// The drop-down's window. `dismiss(lost_focus)` is called when it should close: on Esc, when
    /// the system asks it to close, and when it loses the focus.
    pub fn new_popup(dismiss: impl Fn(bool) + 'static) -> Result<TrayWindow, slint::PlatformError> {
        let popup = TrayWindow::new()?;
        // Windows 11 rounds the window and draws its shadow; on macOS the window is transparent
        // around the rounded card, and the system shadow follows the card.
        popup.set_rounded(cfg!(target_os = "macos"));
        let dismiss = Rc::new(dismiss);
        {
            let dismiss = dismiss.clone();
            popup.on_dismiss(move || dismiss(false));
        }
        {
            let dismiss = dismiss.clone();
            popup.window().on_close_requested(move || {
                dismiss(false);
                slint::CloseRequestResponse::KeepWindowShown
            });
        }
        let (mut fresh, mut focused) = (true, false);
        popup.window().on_winit_window_event(move |_window, event| {
            // The first event comes once the window exists.
            if std::mem::take(&mut fresh) {
                #[cfg(windows)]
                _window.with_winit_window(set_up);
            }
            match event {
                WindowEvent::Focused(true) => focused = true,
                // Only a focus it had (winit may also say "not focused" as the window appears).
                WindowEvent::Focused(false) if std::mem::take(&mut focused) => dismiss(true),
                _ => {}
            }
            EventResult::Propagate
        });
        Ok(popup)
    }

    /// Windows: no taskbar button (the shell adds it back each time the window is shown), and
    /// Windows 11's rounded corners.
    #[cfg(windows)]
    fn set_up(w: &slint::winit_030::winit::window::Window) {
        use slint::winit_030::winit::platform::windows::{CornerPreference, WindowExtWindows};
        w.set_skip_taskbar(true);
        w.set_corner_preference(CornerPreference::Round);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_round_trip() {
        for c in [
            TrayCommand::TogglePlay,
            TrayCommand::Next,
            TrayCommand::Previous,
            TrayCommand::Seek(0.25),
            TrayCommand::OpenMain(None),
            TrayCommand::OpenMain(Some("lychee-1-2_TIME3".into())),
            TrayCommand::Quit,
            TrayCommand::Shown(true),
            TrayCommand::Shown(false),
        ] {
            assert_eq!(TrayCommand::parse(&c.word()), Some(c));
        }
        // "ready" is the helper's own word (`HelperEvent::Ready`).
        assert_eq!(TrayCommand::parse("ready"), None);
        assert_eq!(TrayCommand::parse("seek x"), None);
    }

    #[test]
    fn the_drop_down_hangs_under_the_icon() {
        // A 340 × 168 card with 16 px of shadow around it, under a 16 px icon in a 32 px bar.
        let (x, y) = popup_origin(Rect::new(2000, 8, 16, 16), Rect::new(0, 32, 2560, 1408), 1.0, 372.0, 200.0, 16.0);
        assert_eq!((x, y), (2008 - 170 - 16, 32 + GAP as i32 - 16));
    }

    #[test]
    fn tooltips_say_what_plays() {
        let mut s = MiniState::default();
        assert_eq!(tooltip(&s), "Lychee");
        s.has_track = true;
        s.title = "Song".into();
        assert_eq!(tooltip(&s), "Song");
        s.artist = "Band".into();
        assert_eq!(tooltip(&s), "Song – Band");
    }

    #[test]
    fn the_logo_loads() {
        let icon = icon().expect("the tray icon decodes");
        assert_eq!(icon.rgba.len(), (icon.size * icon.size * 4) as usize);
    }
}
