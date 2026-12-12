//! Android: the OS integration that needs Java.
//!
//! * **The media session.** Java's `PlaybackService` owns it, together with the playback
//!   notification, the foreground service that keeps Lychee playing in the background, audio focus
//!   and the "headphones unplugged" pause. The session feeds the lock screen, Quick Settings' media
//!   player, Bluetooth and headset buttons and watches. [`Backend`] sends it the song and the
//!   playback state; its buttons come back as [`MediaAction`]s.
//! * **What only an Activity can do:** asking for access to music (and, optionally, to all files,
//!   for cover images and lyrics files), the system folder picker, opening links, the colour of the
//!   status bar icons, and going to the background on Back.
//!
//! The Java side is `packaging/android/java/io/github/noffee25/lychee/Bridge.java`. Its static
//! methods are called from here, on Lychee's UI thread (they hand the work to Android's main thread
//! and return at once), and its `native` methods are registered from here by [`init`]. What Java
//! reports arrives on Android's main thread: it's queued in channels, and [`set_waker`]'s callback
//! asks Lychee's UI thread to pick it up straight away.
//!
//! This talks to Java through the raw JNI function table (`jni-sys`, which the `ndk` crate already
//! brings): a handful of calls with plain arguments doesn't need more. Strings go over as UTF-16, so
//! titles with emoji or other characters outside the BMP arrive intact.

use std::ffi::{CStr, c_void};
use std::path::PathBuf;
use std::ptr;
use std::sync::{Arc, Mutex, OnceLock};

use crossbeam_channel::{Receiver, Sender};
use jni_sys::{
    JNI_EDETACHED, JNI_FALSE, JNI_OK, JNI_TRUE, JNI_VERSION_1_6, JNIEnv, JNINativeMethod, JavaVM, jboolean, jclass, jint,
    jlong, jmethodID, jobject, jstring, jvalue,
};

use crate::{MediaAction, Playback, Repeat, Update};

/// Call a JNI function through the environment's function table.
macro_rules! jcall {
    ($env:expr, $f:ident $(, $arg:expr)* $(,)?) => {
        ((**$env.0).$f.expect(concat!("JNI function ", stringify!($f))))($env.0 $(, $arg)*)
    };
}

const BRIDGE_CLASS: &str = "io.github.noffee25.lychee.Bridge";

/// What Java reports besides media actions.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The answer to [`request_music_access`]: whether Lychee may now read music files.
    MusicAccess(bool),
    /// The folder chosen in [`pick_folder`], or `None` when the picker was cancelled or the folder
    /// can't be read by path (a cloud provider's, for example).
    FolderPicked(Option<PathBuf>),
    /// Back from the system's "All files access" screen ([`request_all_files_access`]): whether
    /// Lychee has it now.
    AllFilesAccess(bool),
}

type Waker = Arc<dyn Fn() + Send + Sync>;

static ACTIONS: Mutex<Option<Sender<MediaAction>>> = Mutex::new(None);
static EVENTS: Mutex<Option<Sender<Event>>> = Mutex::new(None);
static WAKER: Mutex<Option<Waker>> = Mutex::new(None);
static BRIDGE: OnceLock<GlobalClass> = OnceLock::new();

/// A JNI global reference to the `Bridge` class. Global references may be used from any thread.
struct GlobalClass(jclass);
unsafe impl Send for GlobalClass {}
unsafe impl Sync for GlobalClass {}

/// Register the `native` methods of `Bridge` and start listening for its [`Event`]s. Call once the
/// Activity is running (from `android_main`); calling it again (a new Activity in the same
/// process) replaces the receiver.
pub fn init() -> Option<Receiver<Event>> {
    let (tx, rx) = crossbeam_channel::unbounded();
    *EVENTS.lock().ok()? = Some(tx);
    with_env(|env| unsafe {
        let class = bridge(env)?;
        let methods = [
            JNINativeMethod {
                name: c"nativeAction".as_ptr().cast_mut(),
                signature: c"(IJ)V".as_ptr().cast_mut(),
                fnPtr: native_action as *mut c_void,
            },
            JNINativeMethod {
                name: c"nativeEvent".as_ptr().cast_mut(),
                signature: c"(ILjava/lang/String;)V".as_ptr().cast_mut(),
                fnPtr: native_event as *mut c_void,
            },
        ];
        let ok = jcall!(env, RegisterNatives, class, methods.as_ptr(), methods.len() as jint) == JNI_OK;
        if !ok {
            env.clear_exception();
            tracing::warn!("couldn't register Lychee's native methods with the Java bridge");
        }
        ok.then_some(())
    })?;
    Some(rx)
}

/// Called (on Android's main thread) whenever a media action or an [`Event`] has been queued, so
/// the UI thread can handle it without waiting for its next timer tick.
pub fn set_waker(waker: impl Fn() + Send + Sync + 'static) {
    if let Ok(mut slot) = WAKER.lock() {
        *slot = Some(Arc::new(waker));
    }
}

fn wake() {
    let waker = WAKER.lock().ok().and_then(|slot| slot.clone());
    if let Some(waker) = waker {
        waker();
    }
}

/// Whether Lychee may read the music on the device (Android 13 and later: "Music and audio";
/// before that, storage).
pub fn has_music_access() -> bool {
    call_bool(c"hasMusicAccess", c"()Z", &[]).unwrap_or(false)
}

/// Ask for access to music. The answer arrives as [`Event::MusicAccess`].
pub fn request_music_access() {
    call(c"requestMusicAccess", c"()V", &[]);
}

/// Whether Lychee can read every file in shared storage, which is what reading cover images
/// (`cover.jpg`) and `.lrc` lyrics next to the songs takes from Android 11 on. Always true before
/// that, when access to music covers it.
pub fn has_all_files_access() -> bool {
    call_bool(c"hasAllFilesAccess", c"()Z", &[]).unwrap_or(false)
}

/// Open the system's "All files access" screen for Lychee. The outcome arrives as
/// [`Event::AllFilesAccess`] when the user comes back.
pub fn request_all_files_access() {
    call(c"requestAllFilesAccess", c"()V", &[]);
}

/// Show the system's folder picker. The choice arrives as [`Event::FolderPicked`].
pub fn pick_folder() {
    call(c"pickFolder", c"()V", &[]);
}

/// Open a link in the browser (or whichever app handles it).
pub fn open_url(url: &str) -> bool {
    call(c"openUrl", c"(Ljava/lang/String;)V", &[Arg::Str(url)])
}

/// Go to the background, as Home does, instead of closing: Lychee keeps running (and playing), and
/// comes back as it was.
pub fn move_to_back() {
    call(c"moveToBack", c"()V", &[]);
}

/// Whether the system is in dark mode, or `None` when Java can't be asked.
pub fn is_night_mode() -> Option<bool> {
    call_bool(c"isNightMode", c"()Z", &[])
}

/// Dark status and navigation bar icons (for a light theme) or light ones (for a dark theme).
pub fn set_light_system_bars(light: bool) {
    call(c"setLightSystemBars", c"(Z)V", &[Arg::Bool(light)]);
}

/// The shared "Music" folder (usually `/storage/emulated/0/Music`).
pub fn music_folder() -> Option<PathBuf> {
    call_string(c"musicFolder", c"()Ljava/lang/String;", &[]).filter(|s| !s.is_empty()).map(PathBuf::from)
}

/// The media session's half on this side: forwards updates to `PlaybackService`.
pub(crate) struct Backend;

impl Backend {
    pub(crate) fn start(actions: Sender<MediaAction>) -> Backend {
        if let Ok(mut slot) = ACTIONS.lock() {
            *slot = Some(actions);
        }
        Backend
    }

    pub(crate) fn send(&self, update: Update) {
        match update {
            Update::Metadata(Some(now)) => {
                let art = now.art_path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                call(
                    c"setMetadata",
                    c"(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;JLjava/lang/String;Z)V",
                    &[
                        Arg::Str(&now.title),
                        Arg::Str(&now.artist),
                        Arg::Str(&now.album),
                        Arg::Long(now.duration_ms as i64),
                        Arg::Str(&art),
                        Arg::Bool(now.liked),
                    ],
                );
            }
            Update::Metadata(None) => {
                call(c"clearMetadata", c"()V", &[]);
            }
            Update::Playback(playback) => {
                let state = match playback {
                    Playback::Stopped => 0,
                    Playback::Playing => 1,
                    Playback::Paused => 2,
                };
                call(c"setPlayback", c"(I)V", &[Arg::Int(state)]);
            }
            // The session works the position out from the playback state, so the regular updates only
            // correct drift; a seek is published at once.
            Update::Position(ms) => {
                call(c"setPosition", c"(J)V", &[Arg::Long(ms as i64)]);
            }
            Update::Seeked(ms) => {
                call(c"seekedTo", c"(J)V", &[Arg::Long(ms as i64)]);
            }
            Update::Shuffle(on) => {
                call(c"setShuffle", c"(Z)V", &[Arg::Bool(on)]);
            }
            Update::Repeat(repeat) => {
                let mode = match repeat {
                    Repeat::Off => 0,
                    Repeat::All => 1,
                    Repeat::One => 2,
                };
                call(c"setRepeat", c"(I)V", &[Arg::Int(mode)]);
            }
            Update::Liked(on) => {
                call(c"setLiked", c"(Z)V", &[Arg::Bool(on)]);
            }
            Update::Accent(rgb) => {
                call(c"setAccent", c"(I)V", &[Arg::Int((0xff00_0000 | rgb) as i32)]);
            }
            // The system volume is the volume on a phone.
            Update::Volume(_) => {}
        }
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        // Lychee is shutting down: end the session, the notification and the service.
        call(c"release", c"()V", &[]);
        if let Ok(mut slot) = ACTIONS.lock() {
            *slot = None;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Java calling in

/// `Bridge.nativeAction(int what, long arg)`: a button in the notification, on the lock screen, on
/// headphones; audio focus; headphones unplugged.
extern "system" fn native_action(_env: *mut JNIEnv, _class: jclass, what: jint, arg: jlong) {
    let action = match what {
        0 => MediaAction::Play,
        1 => MediaAction::Pause,
        2 => MediaAction::PlayPause,
        3 => MediaAction::Next,
        4 => MediaAction::Previous,
        5 => MediaAction::SetPosition(arg.max(0) as u64),
        6 => MediaAction::Stop,
        7 => MediaAction::ToggleLike,
        8 => MediaAction::SetShuffle(arg != 0),
        9 => MediaAction::SetRepeat(match arg {
            1 => Repeat::All,
            2 => Repeat::One,
            _ => Repeat::Off,
        }),
        10 => MediaAction::SeekBy(arg),
        11 => MediaAction::Raise,
        _ => return,
    };
    let tx = ACTIONS.lock().ok().and_then(|slot| slot.clone());
    if let Some(tx) = tx {
        let _ = tx.send(action);
        wake();
    }
}

/// `Bridge.nativeEvent(int what, String text)`: 0 = music access ("granted" or not), 1 = a folder
/// picked (its path, or null), 2 = all files access ("granted" or not).
extern "system" fn native_event(env: *mut JNIEnv, _class: jclass, what: jint, text: jstring) {
    let text = unsafe { read_string(Env(env), text) };
    let event = match what {
        0 => Event::MusicAccess(text.as_deref() == Some("granted")),
        1 => Event::FolderPicked(text.filter(|t| !t.is_empty()).map(PathBuf::from)),
        2 => Event::AllFilesAccess(text.as_deref() == Some("granted")),
        _ => return,
    };
    let tx = EVENTS.lock().ok().and_then(|slot| slot.clone());
    if let Some(tx) = tx {
        let _ = tx.send(event);
        wake();
    }
}

// ---------------------------------------------------------------------------------------------
// Calling Java

enum Arg<'a> {
    Str(&'a str),
    Long(i64),
    Int(i32),
    Bool(bool),
}

/// Call a `static void` method of `Bridge`. False if it couldn't be called (or threw).
fn call(name: &CStr, sig: &CStr, args: &[Arg]) -> bool {
    with_env(|env| unsafe {
        let (class, method, values) = prepare(env, name, sig, args)?;
        jcall!(env, CallStaticVoidMethodA, class, method, values.as_ptr());
        (!env.clear_exception()).then_some(())
    })
    .is_some()
}

fn call_bool(name: &CStr, sig: &CStr, args: &[Arg]) -> Option<bool> {
    with_env(|env| unsafe {
        let (class, method, values) = prepare(env, name, sig, args)?;
        let result = jcall!(env, CallStaticBooleanMethodA, class, method, values.as_ptr());
        (!env.clear_exception()).then_some(result == JNI_TRUE)
    })
}

fn call_string(name: &CStr, sig: &CStr, args: &[Arg]) -> Option<String> {
    with_env(|env| unsafe {
        let (class, method, values) = prepare(env, name, sig, args)?;
        let result = jcall!(env, CallStaticObjectMethodA, class, method, values.as_ptr());
        if env.clear_exception() {
            return None;
        }
        read_string(env, result)
    })
}

/// The class, the method and the arguments as JNI values (strings become local references, freed
/// with the frame `with_env` pushed).
unsafe fn prepare(env: Env, name: &CStr, sig: &CStr, args: &[Arg]) -> Option<(jclass, jmethodID, Vec<jvalue>)> {
    unsafe {
        let class = bridge(env)?;
        let method = jcall!(env, GetStaticMethodID, class, name.as_ptr(), sig.as_ptr());
        if method.is_null() || env.clear_exception() {
            tracing::warn!("the Java bridge has no method {name:?} {sig:?}");
            return None;
        }
        let mut values = Vec::with_capacity(args.len());
        for arg in args {
            values.push(match arg {
                Arg::Str(s) => jvalue { l: new_string(env, s)? },
                Arg::Long(v) => jvalue { j: *v },
                Arg::Int(v) => jvalue { i: *v },
                Arg::Bool(v) => jvalue { z: if *v { JNI_TRUE } else { JNI_FALSE } as jboolean },
            });
        }
        Some((class, method, values))
    }
}

/// `Bridge`, loaded through the app's class loader. (On a thread that native code attached,
/// `FindClass` only sees the system's classes.) Loaded once per process: the class outlives
/// Activities.
unsafe fn bridge(env: Env) -> Option<jclass> {
    if let Some(class) = BRIDGE.get() {
        return Some(class.0);
    }
    unsafe {
        // android-activity hands ndk-context the Application, which lives as long as the process.
        let app = ndk_context::android_context().context() as jobject;
        if app.is_null() {
            return None;
        }
        let app_class = jcall!(env, GetObjectClass, app);
        let get_loader = jcall!(env, GetMethodID, app_class, c"getClassLoader".as_ptr(), c"()Ljava/lang/ClassLoader;".as_ptr());
        if get_loader.is_null() || env.clear_exception() {
            return None;
        }
        let loader = jcall!(env, CallObjectMethodA, app, get_loader, ptr::null());
        if loader.is_null() || env.clear_exception() {
            return None;
        }
        let loader_class = jcall!(env, GetObjectClass, loader);
        let load = jcall!(
            env,
            GetMethodID,
            loader_class,
            c"loadClass".as_ptr(),
            c"(Ljava/lang/String;)Ljava/lang/Class;".as_ptr()
        );
        if load.is_null() || env.clear_exception() {
            return None;
        }
        let args = [jvalue { l: new_string(env, BRIDGE_CLASS)? }];
        let class = jcall!(env, CallObjectMethodA, loader, load, args.as_ptr());
        if class.is_null() || env.clear_exception() {
            tracing::warn!("couldn't load {BRIDGE_CLASS}");
            return None;
        }
        let global = jcall!(env, NewGlobalRef, class);
        if global.is_null() {
            return None;
        }
        if BRIDGE.set(GlobalClass(global)).is_err() {
            // Another thread got there first.
            jcall!(env, DeleteGlobalRef, global);
        }
        BRIDGE.get().map(|c| c.0)
    }
}

/// A Java string from UTF-16 (JNI's `NewStringUTF` wants "modified UTF-8", which encodes characters
/// outside the BMP differently from Rust's UTF-8).
unsafe fn new_string(env: Env, s: &str) -> Option<jstring> {
    let units: Vec<u16> = s.encode_utf16().collect();
    let string = unsafe { jcall!(env, NewString, units.as_ptr(), units.len() as jint) };
    (!string.is_null()).then_some(string)
}

unsafe fn read_string(env: Env, s: jstring) -> Option<String> {
    if s.is_null() {
        return None;
    }
    unsafe {
        let len = jcall!(env, GetStringLength, s);
        let chars = jcall!(env, GetStringChars, s, ptr::null_mut());
        if chars.is_null() {
            return None;
        }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(chars, len.max(0) as usize));
        jcall!(env, ReleaseStringChars, s, chars);
        Some(text)
    }
}

/// A JNI environment for the current thread.
#[derive(Clone, Copy)]
struct Env(*mut JNIEnv);

impl Env {
    /// Clear a pending Java exception (logging it). True if there was one.
    unsafe fn clear_exception(self) -> bool {
        unsafe {
            if jcall!(self, ExceptionCheck) == JNI_TRUE {
                jcall!(self, ExceptionDescribe);
                jcall!(self, ExceptionClear);
                true
            } else {
                false
            }
        }
    }
}

/// Run `f` with the current thread's JNI environment, inside a local reference frame. Lychee's UI
/// thread is already attached (android-activity attaches `android_main`); another thread is
/// attached for the call and detached after it.
fn with_env<R>(f: impl FnOnce(Env) -> Option<R>) -> Option<R> {
    let vm = ndk_context::android_context().vm() as *mut JavaVM;
    if vm.is_null() {
        return None;
    }
    unsafe {
        let mut raw: *mut c_void = ptr::null_mut();
        let mut attached_here = false;
        match ((**vm).GetEnv?)(vm, &mut raw, JNI_VERSION_1_6) {
            JNI_OK => {}
            JNI_EDETACHED => {
                if ((**vm).AttachCurrentThread?)(vm, &mut raw, ptr::null_mut()) != JNI_OK {
                    return None;
                }
                attached_here = true;
            }
            _ => return None,
        }
        let env = Env(raw.cast());
        let result = if jcall!(env, PushLocalFrame, 16) == JNI_OK {
            let result = f(env);
            env.clear_exception();
            jcall!(env, PopLocalFrame, ptr::null_mut());
            result
        } else {
            env.clear_exception();
            None
        };
        if attached_here {
            if let Some(detach) = (**vm).DetachCurrentThread {
                detach(vm);
            }
        }
        result
    }
}
