//! Android: the entry point, and what only the phone needs.
//!
//! Slint's android-activity backend loads `liblychee.so` into Lychee's `NativeActivity` (see
//! `packaging/android`) and calls [`android_main`] on a thread of its own. That thread is Lychee's UI
//! thread: it builds the phone interface (`ui/phone/phone.slint`) around the same controller as the
//! desktop and runs until the Activity is destroyed.
//!
//! Lychee keeps running in the background: Back on the first page moves the task behind instead of
//! closing it (`Bridge.moveToBack`), and `PlaybackService` keeps the process in the foreground
//! while music plays. When Android does destroy the Activity (swiped away from Recents, say), the
//! session is saved and playback stops; the next launch picks up where it left off. Slint can only
//! be set up once per process, so `MainActivity.onDestroy` ends the process once this side has
//! shut down, and every launch starts a fresh one.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

use slint::ComponentHandle;
use slint::android::AndroidApp;
use slint::android::android_activity::ndk::configuration::UiModeNight;
use slint::android::android_activity::{MainEvent, PollEvent};

use crate::app::{Action, Dispatcher};
use crate::{AppWindow, settings};

/// How often the controller ticks: on screen (progress, animations of state), and in the background
/// while playing (track changes, scrobbling) or paused. Notification buttons wake it at once either
/// way, through `lychee_platform::android::set_waker`.
const TICK_SHOWN: Duration = Duration::from_millis(50);
const TICK_PLAYING: Duration = Duration::from_millis(250);
const TICK_IDLE: Duration = Duration::from_secs(1);

thread_local! {
    /// The controller and its timer, for Android's lifecycle events and for what Java reports
    /// (those arrive through `slint::invoke_from_event_loop`, on this thread).
    static RUNNING: RefCell<Option<Running>> = const { RefCell::new(None) };
}

struct Running {
    dispatcher: Weak<Dispatcher>,
    ticker: Rc<slint::Timer>,
    events: Option<crossbeam_channel::Receiver<lychee_platform::android::Event>>,
    shown: bool,
}

/// Called by android-activity, on a thread of its own, when the Activity starts. Returns when the
/// Activity is destroyed; Java waits for that before it finishes destroying it.
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    logcat::install();
    if let Err(e) = run(app) {
        tracing::error!("Lychee stopped: {e:#}");
    }
    RUNNING.with(|r| r.borrow_mut().take());
}

fn run(app: AndroidApp) -> anyhow::Result<()> {
    let home = app.internal_data_path().ok_or_else(|| anyhow::anyhow!("Android gave Lychee no data folder"))?;
    let paths = settings::Paths::in_folder(&home);
    let events = lychee_platform::android::init();
    lychee_platform::android::set_waker(|| {
        let _ = slint::invoke_from_event_loop(drain_events);
    });
    {
        let config_app = app.clone();
        slint::android::init_with_event_listener(app.clone(), move |event| on_poll_event(&config_app, event))?;
    }

    let mut settings = settings::Settings::load(&paths.config_file);
    // A phone's volume is the system's: Lychee plays at full scale.
    settings.volume = 1.0;
    settings.muted = false;
    let services = crate::start_services(paths, settings, false, true, None, false)?;

    let ui = AppWindow::new()?;
    let (dispatcher, ticker) = crate::start_app(&ui, services);
    let ticker = Rc::new(ticker);
    RUNNING.with(|r| {
        *r.borrow_mut() =
            Some(Running { dispatcher: Rc::downgrade(&dispatcher), ticker: ticker.clone(), events, shown: true })
    });
    // Slow the timer down while Lychee is out of sight.
    let _pace = {
        let d = Rc::downgrade(&dispatcher);
        let t = Rc::downgrade(&ticker);
        let pace = slint::Timer::default();
        pace.start(slint::TimerMode::Repeated, Duration::from_secs(1), move || {
            let (Some(d), Some(t)) = (d.upgrade(), t.upgrade()) else { return };
            let shown = RUNNING.with(|r| r.borrow().as_ref().is_some_and(|r| r.shown));
            let interval = if shown {
                TICK_SHOWN
            } else if d.with_app(|a| a.is_playing()).unwrap_or(false) {
                TICK_PLAYING
            } else {
                TICK_IDLE
            };
            if t.interval() != interval {
                t.set_interval(interval);
            }
        });
        pace
    };

    dispatcher.dispatch(Action::SystemThemeChanged(is_dark(&app)));
    dispatcher.dispatch(Action::MusicAccess {
        granted: lychee_platform::android::has_music_access(),
        default_folder: lychee_platform::android::music_folder(),
    });
    dispatcher.dispatch(Action::AllFilesAccess(lychee_platform::android::has_all_files_access()));

    ui.show()?;
    slint::run_event_loop()?;
    // The Activity is gone: save everything, stop playing, and end the notification.
    dispatcher.with_app(|a| a.shutdown());
    drop(ui);
    drop(dispatcher);
    Ok(())
}

/// Java knows: android-activity's configuration (`app.config()`) keeps the theme Lychee started
/// with when it changes while Lychee runs.
fn is_dark(app: &AndroidApp) -> bool {
    lychee_platform::android::is_night_mode().unwrap_or_else(|| app.config().ui_mode_night() == UiModeNight::Yes)
}

/// Android's lifecycle, as android-activity reports it (after Slint has handled the event).
fn on_poll_event(app: &AndroidApp, event: &PollEvent<'_>) {
    let action = match event {
        PollEvent::Main(MainEvent::Resume { .. }) => Some(Action::Background(false)),
        // Out of sight (Home, another app, the screen turned off): save now, Android may end the
        // process later without asking.
        PollEvent::Main(MainEvent::Pause) => Some(Action::Background(true)),
        PollEvent::Main(MainEvent::SaveState { .. }) => Some(Action::Background(true)),
        PollEvent::Main(MainEvent::ConfigChanged { .. }) => Some(Action::SystemThemeChanged(is_dark(app))),
        _ => None,
    };
    let Some(action) = action else { return };
    if let Action::Background(hidden) = action {
        RUNNING.with(|r| {
            if let Some(r) = r.borrow_mut().as_mut() {
                r.shown = !hidden;
                if !hidden {
                    r.ticker.set_interval(TICK_SHOWN);
                }
            }
        });
    }
    if let Some(d) = dispatcher() {
        d.dispatch(action);
    }
}

fn dispatcher() -> Option<Rc<Dispatcher>> {
    RUNNING.with(|r| r.borrow().as_ref().and_then(|r| r.dispatcher.upgrade()))
}

/// Java queued a media action or an event: handle it now rather than at the next tick.
fn drain_events() {
    let Some(d) = dispatcher() else { return };
    // Media actions are drained by the tick.
    d.dispatch(Action::Tick);
    let events: Vec<_> = RUNNING.with(|r| {
        r.borrow().as_ref().and_then(|r| r.events.as_ref()).map(|rx| rx.try_iter().collect()).unwrap_or_default()
    });
    for event in events {
        use lychee_platform::android::Event;
        d.dispatch(match event {
            Event::MusicAccess(granted) => {
                Action::MusicAccess { granted, default_folder: lychee_platform::android::music_folder() }
            }
            Event::FolderPicked(Some(path)) => Action::AddFolderPath(path),
            Event::FolderPicked(None) => Action::FolderNotReadable,
            Event::AllFilesAccess(granted) => Action::AllFilesAccess(granted),
        });
    }
}

/// `tracing` output and panics go to logcat (`adb logcat -s lychee`).
mod logcat {
    use std::ffi::{CString, c_char, c_int};
    use std::io::{self, Write};

    use tracing::{Level, Metadata};
    use tracing_subscriber::fmt::MakeWriter;
    use tracing_subscriber::prelude::*;

    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }

    const DEBUG: c_int = 3;
    const INFO: c_int = 4;
    const WARN: c_int = 5;
    const ERROR: c_int = 6;

    pub fn install() {
        let _ = tracing_subscriber::registry()
            .with(tracing_subscriber::fmt::layer().with_writer(Logcat).with_ansi(false).without_time().with_target(true))
            .with(crate::log_filter())
            .try_init();
        std::panic::set_hook(Box::new(|info| {
            write(ERROR, &format!("{info}\n{}", std::backtrace::Backtrace::force_capture()));
        }));
    }

    /// Log lines one by one (logcat cuts long messages off).
    fn write(priority: c_int, text: &str) {
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            if let Ok(line) = CString::new(line.replace('\0', "")) {
                unsafe {
                    __android_log_write(priority, c"lychee".as_ptr(), line.as_ptr());
                }
            }
        }
    }

    struct Logcat;

    /// Collects one formatted event and logs it when dropped.
    pub struct Line {
        priority: c_int,
        text: Vec<u8>,
    }

    impl Write for Line {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.text.extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Drop for Line {
        fn drop(&mut self) {
            write(self.priority, &String::from_utf8_lossy(&self.text));
        }
    }

    impl<'a> MakeWriter<'a> for Logcat {
        type Writer = Line;

        fn make_writer(&'a self) -> Line {
            Line { priority: INFO, text: Vec::new() }
        }

        fn make_writer_for(&'a self, meta: &Metadata<'_>) -> Line {
            let priority = match *meta.level() {
                Level::ERROR => ERROR,
                Level::WARN => WARN,
                Level::INFO => INFO,
                _ => DEBUG,
            };
            Line { priority, text: Vec::new() }
        }
    }
}
