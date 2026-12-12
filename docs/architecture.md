# Lychee: architecture

Lychee will be extended a lot (more scrobblers, remote libraries, plugins, new UIs), so every subsystem
lives in its own crate with a small API. The UI never talks to services directly.

## Principles

1. **One controller, many clients.** Every UI callback becomes an `Action` handled by a single
   controller (`crates/lychee/src/app.rs`). OS media controls send `MediaAction`s that the controller
   handles the same way, and a future CLI, remote API or plugin can do so too.
2. **Real-time safety.** The audio callback never allocates, locks (except a non-blocking `try_lock`) or
   touches the disk.
3. **Services report back through channels.** The engine, scanner, image decoder, Last.fm worker and
   media controls run on their own threads. The UI thread polls their channels 20 times a second.
4. **The database is a cache.** Files on disk are the truth. Deleting the database only loses likes, play
   counts and playlists; everything else comes back with a rescan.

## Crates

```
crates/
├─ lychee-core       Track/Album/Playlist model, the play Queue (shuffle, repeat, play-next), helpers
├─ lychee-audio      Engine: Symphonia demux/decode (+ pure-Rust Opus), remix, per-track gain, rubato
│                    resample, lock-free ring buffer, cpal output, gapless hand-over, clickless fades;
│                    BS.1770 / EBU R128 loudness meter (loudness.rs)
├─ lychee-library    Scanner (walkdir + scoped threads + lofty), artwork cache and colours, SQLite store,
│                    in-memory LibraryIndex with fuzzy search, LRC parsing
├─ lychee-lastfm     Last.fm client (auth, now playing, scrobble, love) and a background Scrobbler
│                    with a persistent offline queue
├─ lychee-platform   MediaControls: MPRIS (mpris-server) on Linux, SMTC (windows crate) on Windows,
│                    Now Playing (objc2-media-player, on the main thread) on macOS, a media session
│                    (Java, through JNI) on Android; the tray icon (XEmbed / StatusNotifierItem,
│                    Shell_NotifyIconW, NSStatusItem); one instance
├─ lychee-tagger     Tag editor engine: read/write with lofty (lossless split/merge), EasyTAG masks,
│                    text clean-up, a Session with pending changes, multi-selection and undo
├─ lychee-lookup     MusicBrainz (rate-limited), Cover Art Archive and LRCLIB clients; album
│                    detection from tags and folder names; candidate scoring and track matching
└─ lychee            The app, a library (lib.rs) with a thin desktop binary (main.rs): Slint UI
                     (ui/*.slint, and ui/phone/ on Android), controller, settings, image cache, mini
                     player, tray drop-down (tray.rs), tag editor page (editor.rs), Android entry (android.rs)
```

Only `lychee` depends on Slint, and only `lychee-platform` has OS-specific code (besides the app's Android
entry point). Everything else is plain,
testable Rust: `cargo test --workspace` runs 147 tests. They include an end-to-end scan of a temporary
music folder and tag round trips through seven container formats.

## Runtime

```
 Slint UI thread ── Action ──► Dispatcher ──► App (controller) ──► Engine handle ──► lychee-audio thread
        ▲                                        │   │   │              decode ► remix ► resample ► ring buffer
        │                                        │   │   │                                       ▼
        └── models / globals ◄───────────────────┘   │   │                               cpal callback (RT)
                                                     │   ├─► scan thread (one worker per core) ─► SQLite
              20 Hz tick: engine events, position,   │   ├─► image decode threads (covers for visible rows)
              scan progress, Last.fm status,          │   ├─► Last.fm Scrobbler thread (offline queue on disk)
              media actions, decoded images           │   └─► MPRIS / SMTC thread ◄── media keys, desktop widgets
```

- **Dispatcher.** Slint can invoke callbacks while Rust is setting properties (re-entrancy). Actions go
  into a queue and run when the controller is free, so nested callbacks never cause borrow panics.
- **Lazy models.** Grids and long lists use `LazyModel`, which builds rows only when the view asks for
  them and refreshes a row when its cover finishes decoding. A 50,000-song list costs only what's on screen.
  Row builders read live state when they run: the playing track and album through shared cells
  (`NowIds`), and tracks from `library.index()`. That way a `refresh()` shows a new highlight, like or
  edited title without rebuilding the page.
- **Covers.** The artwork cache keeps a 320 px thumbnail and a 720 px version of each image. The GL renderer
  draws images without mipmaps, so one shown at less than half its size sparkles. `ImageCache` therefore scales
  a cover that's always drawn at one size (rows, headers, the player bar) to that size in physical pixels, for
  the main window's scale factor. When that changes, the views are rebuilt. Album tiles, whose width follows the
  window, get the thumbnail. The player bar, mini player and drop-down each get the now-playing cover at their
  own size (`Player.now.small-cover`), and the Linux helpers scale the thumbnail themselves. The phone interface
  has its own table of sizes (`cfg(phone_ui)`).
- **Engine tokens.** Each loaded or pre-loaded track gets a token. The engine reports `Loaded`, `Started`
  (audible, which is how gapless hand-overs are detected), `Ended` and `Error` per token, and exposes the
  audible position through atomics.
- **Volume levelling.** The scanner reads ReplayGain tags into the database; `Library::measure_loudness`
  measures songs without them on half the cores, in the background, and saves each batch (a measurement
  survives tag edits as long as the duration and codec stay the same). `lychee_core::gain::choose` picks
  album or track gain, and the app passes it with `Engine::load`/`preload` as a linear factor. The engine
  multiplies samples while decoding, so the gain switches on the exact sample of a gapless hand-over;
  `Engine::set_gain` re-decodes from the audible position, so turning levelling on or off is heard at once.
- **Equalizer, crossfeed and mono** (`lychee_audio::dsp`) run in the audio callback, after the ring buffer, so
  moving a band is heard within milliseconds. `EqDesign::new` turns the ten band settings into peaking
  filters (overlapping 1.5-octave bands, solved so the curve passes through every setting) and a pre-amp
  that makes room for the biggest boost. The UI thread hands the design to the callback through atomics
  behind a version counter (`DspParams`); the callback glides to new settings and bypasses itself when
  everything is off. The app draws the same `curve_db` in Settings → Audio. Mono comes last in the chain,
  (L + R) / 2 on the front pair, and fades crossfeed out while it's on.
- **One instance** (`lychee_platform::instance`). The first Lychee locks `instance.lock` in its data folder
  and listens on a Unix socket (Windows: a loopback port with a key). A later launch with the lock taken
  sends its files and exits; the running app plays them on its next tick. While shutting down it stops
  answering, and a new launch waits for the lock instead.
- **Album handles.** Album ids are 63-bit hashes and Slint ints are 32-bit, so the UI uses session-local
  handles that map back to ids.

## Tag editor

`EditorCtl` (`crates/lychee/src/editor.rs`) owns a `lychee_tagger::Session` and mirrors it into the
`Editor` global. Reading and saving run on worker threads, and so do lookups. Their results come back
through a channel polled on the tick, and they refer to files by path because indices change when files
are added or closed. Edits live in memory until saved:

```
 select / type ─► Session::set_field (one undo step per field while typing)
 Scanner ───────► Session::fill_from_names / rename_from_tags / cleanup
 Look up ───────► matching::guess ─► find_candidates (MusicBrainz) ─► Session::apply
                   └─► Cover Art Archive / LRCLIB downloads ─► Session::set_pictures / apply
 Save ──────────► SaveJob::run (write tags, then rename) ─► Library::refresh_files ─► views refresh
```

- **Lossless writing.** lofty's generic `Tag` can't hold every ID3v2 frame or MP4 atom, so MP3, WAV, AIFF,
  AAC and MP4 files are edited through `SplitTag`/`MergeTag`. The editor changes the part it understands
  and the rest goes back untouched. The main tag is made to match the editor exactly; secondary tags
  (ID3v1, APE) only receive the fields that changed.
- **Library identity.** `Library::refresh_files` moves the database row to the new path before re-reading
  the tags, so track ids (and with them likes, play counts and playlists) survive renames.
- **Inputs.** Text inputs are filled from Rust only when `Editor.generation` changes (selection, undo, a
  tool), never while the user types, so model updates can't fight with the cursor.

## Mini player

On X11, Windows and macOS the mini player is a second Slint window. Wayland has no way for an app to stay above
other windows, so on a Wayland session Lychee starts itself again as `lychee --mini-player`. That helper
forces winit's X11 backend (XWayland), where the window manager honours "keep above". The parent sends
the player state as JSON lines on the helper's stdin and gets button presses back as words on its stdout.
When the parent goes away, the helper's stdin closes and it quits. If XWayland isn't there, the app falls
back to the in-process window. Two Wayland limits shape the rest: a minimised window can't be restored
by the app, and an app can't focus itself. So the main window is hidden rather than minimised while the
mini player is open, and showing it again maps a fresh window.

## Tray icon

A click on the icon drops down a small player (`TrayWindow` in `ui/tray.slint`) next to it. Every backend
reports the click with where the icon is and the usable part of its screen, and `lychee_platform::tray::place`
puts the drop-down below the icon in a top bar or above it in a bottom taskbar, kept on screen. It closes when
it loses the focus, on Esc, and on another click on the icon. A click that takes the focus away from the open
drop-down and lands on the icon closes it rather than opening it again (a 350 ms guard).

- **Linux.** An app can't place its windows on Wayland, so the icon and the drop-down live in a helper on X11
  (XWayland in a Wayland session): `lychee --tray`, fed the same JSON state lines as the mini player helper. It
  answers with words (`toggle-play`, `next`, `previous`, `seek 0.42`, `open-main [TOKEN]`, `quit`). If it quits
  after it got going, the app starts it again (three times at most). The icon is an XEmbed icon on GNOME, whose
  AppIndicator extension hands a legacy icon the click itself and keeps its window where the icon is. Elsewhere it
  is a StatusNotifierItem (KDE, Xfce, wlroots bars), whose `Activate(x, y)` gives the click's position. GNOME
  calls `Activate` only on a double click, so the StatusNotifierItem is GNOME's fallback when the extension's
  legacy tray is off. The XEmbed icon docks again whenever the tray comes back (GNOME turns extensions off on
  the lock screen).
- **The icon on GNOME.** GNOME Shell asks tray icons for a window without an alpha channel and fills in behind
  one with the panel's colour, which made a black square around the icon. It can't take a 32-bit icon window:
  the window it puts such an icon in can't be made, and the X error that follows ends GNOME Shell (and with it a
  Wayland session). So the icon keeps the 24-bit window, and its outline (the pixels it covers at least half
  of) is cut out of the tray's window with the X SHAPE extension; the compositor leaves out the rest. That is
  only done when the tray belongs to the compositing manager. Other trays get the visual they ask for, or a
  background blended with what they show behind the icon.
- **Bringing back a Wayland window.** The expand button has to raise the main window, and on Wayland only a
  window that holds an xdg-activation token may take the focus. GNOME accepts an X11 startup id (a
  `_NET_STARTUP_INFO` "new:" message the helper sends) as such a token. The helper passes it up with
  `open-main`, and the app activates its surface with it on winit's own Wayland connection
  (`lychee_platform::wayland::activate`). Tokens are only made when the main window is a Wayland one
  (`--tokens`), because a startup sequence nobody completes leaves a busy cursor.
- **Windows.** `Shell_NotifyIconW` on a thread of its own, whose hidden window receives the clicks
  (`NOTIFYICON_VERSION_4`, so the keyboard works too). `Shell_NotifyIconGetRect` says where the icon is, the
  monitor's work area where the taskbar isn't, and `TaskbarCreated` puts the icon back after Explorer restarts.
  The drop-down is a window of the app's own, without a taskbar button.
- **macOS.** An `NSStatusItem` with a template image (`assets/macos/menu-bar.png`, black with the shape in its
  alpha), so the menu bar tints it. Opening the drop-down doesn't take the focus from the app in front, so a
  global event monitor reports clicks elsewhere while it is open.
- **Closing to the tray.** Settings → Tray icon can hide the icon (`tray_icon`) or close to the tray
  (`close_to_tray`, only with the icon). Closing the main window then hides it (`CloseRequestResponse::HideWindow`)
  and the music plays on; the drop-down's close button and "Quit Lychee" in the command palette quit (⌘Q on a
  Mac). With unsaved tag edits the main window comes back to ask first. Every backend reports
  `TrayEvent::Shown` when a tray takes the icon or there is none (the Linux helper passes it on as `shown` or
  `no-tray`), and `App::closes_to_tray` only hides the window while a tray shows the icon. On GNOME without the
  AppIndicator extension, closing quits as usual and Settings says why the option is greyed out; the helper keeps
  waiting for an XEmbed tray, so turning the extension on later docks the icon. Whether the main window is a
  Wayland one is remembered as soon as the window exists: a hidden Wayland window is destroyed, and asking only
  then made the expand button drop its token.

## Android

The Android app is the same program: `crates/lychee` is a library, which the desktop binary runs (`lychee::run`)
and Android loads as `liblychee.so`. `start_services` and `start_app` (`lib.rs`) set up the library, engine,
Last.fm, media controls and the controller on both. Only the window differs.

```
 MainActivity (NativeActivity, Java) ── loads ──► liblychee.so: android_main (android.rs), Lychee's UI thread
   │  permissions, folder picker,                    │  Slint (android-activity backend, Skia) ─► ui/phone/phone.slint
   │  system bars, Back                              │  the desktop's App, Dispatcher, Engine, Library, Scrobbler
   ▼                                                 ▼
 Bridge.java ◄──── JNI (lychee_platform::android) ────► MediaControls backend, Event channel + waker
   │
   ▼
 Media.java: MediaSession, MediaStyle notification, PlaybackService (foreground), audio focus, noisy, wake lock
```

- **The phone interface.** `build.rs` compiles `ui/phone/phone.slint` instead of `ui/app.slint` for Android (or
  anywhere with `LYCHEE_PHONE_UI=1`, for headless screenshots) and sets `cfg(phone_ui)`. The phone window has
  the desktop's globals (`AppState`, `Player`, `Actions`, `Theme`), so the controller drives it unchanged; the
  `Phone` global holds what only the phone has (the tab, Now Playing, sheets and dialogs, the system bars' insets).
  Pages appear once Rust sets `Phone.ready`: `init` handlers run inside `AppWindow::new()`, before the
  callbacks are wired, and a page's grid column count reported then went nowhere.
- **The Java side** (`packaging/android/java`). Rust calls `Bridge`'s static methods through the raw JNI
  function table (`jni-sys`, already in the tree through the `ndk` crate); they hand the work to Android's main
  thread and return at once. Java reports back through two native methods registered at start-up: media
  actions go into the `MediaAction` channel like MPRIS's, other events (music access, the picked folder, All
  files access) into their own, and a waker asks Lychee's thread to drain them straight away
  (`slint::invoke_from_event_loop`).
- **Playback in the background.** `Media` publishes the song, cover, state and position to a `MediaSession`
  (lock screen, Quick Settings, Bluetooth, headsets, watches) and builds the MediaStyle notification, coloured
  with the cover's accent, with a heart (`MediaAction::ToggleLike`). Android 13 and newer paint the player with
  the cover and take its colours from it, so a song without one gets artwork drawn in Java (`Media.placeholder`:
  the album's colour from `seed_color`, as in the app, with the note). While music plays, `PlaybackService` runs
  as a media playback foreground service and a partial wake lock is held, so Android stops neither the process
  nor the CPU; paused, it posts the paused notification, then leaves the foreground, and the notification can be
  swiped away. Audio focus pauses for
  calls and other apps (and resumes after a transient loss), and "audio becoming noisy" pauses when headphones
  are unplugged.
- **The lifecycle.** Back on the first page moves the task behind rather than finishing it. Going out of sight
  saves the session (Android may end the process without warning) and slows the controller's tick from 50 ms to
  250 ms while playing, or 1 s when paused; Java's callbacks wake it at once either way. When the Activity is
  destroyed (swiped away from Recents), `android_main` returns after `App::shutdown`, and `MainActivity` ends the
  process: Slint's platform can be set up only once per process, so every launch starts afresh and restores the
  session.
- **Files.** Settings, the database and the artwork cache live in the app's internal storage
  (`Paths::in_folder`). The scanner reads paths, so the system folder picker's tree URI is turned back into one
  (`/storage/emulated/0/…` or the volume's path). Android's media permission lets an app read audio files only;
  cover images and `.lrc` files next to the songs need "All files access", which Settings offers (embedded
  covers and lyrics work without it). Granting it rescans the library, and the scanner reads unchanged songs
  again when they have no artwork but their folder now has an image.
- **Volume** is the system's: the phone build plays at full scale and the volume keys set the media volume.
- **Dark mode.** "System" follows Android's night mode, asked from Java (`Bridge.isNightMode`) on every
  configuration change: android-activity's own copy of the configuration keeps the values Lychee started with.

## Extension points

| To add… | Implement / touch |
|---|---|
| A decoder (FFmpeg, libopus, DSD) | a new variant in `lychee-audio`'s `Decoder` (see `source.rs`) |
| A DSP stage | per track, before the ring buffer: `engine.rs::fill`; live, in the callback: `dsp.rs::Dsp` |
| A library source (Subsonic, Jellyfin) | a sibling of `Library` producing `Track`s; the index and UI are source-agnostic |
| A scrobbler (ListenBrainz) | a sibling of `lychee-lastfm::Scrobbler`; the controller already tracks listens (`lastfm.rs::Listen`) |
| A lyrics or artwork provider | `lychee-library::lyrics::load` / `ArtIngest`; online ones in `lychee-lookup` |
| A metadata source (Discogs, AcoustID) | a sibling of `musicbrainz.rs` producing `Release`s; `matching` scores any source |
| A tag editor tool | a `Session` method (one undo step through `Session::edit`) and a scanner mode |
| OS integration (another OS's media controls) | a backend in `lychee-platform` |
| Something Android can only do in Java | a static method in `Bridge.java`, called from `lychee_platform::android` |
| A new page or panel | a `.slint` view, a `Page` variant and a `refresh_page` arm |
| A command | `palette::Command` + `App::run_command` (it then appears in Ctrl+K) |

Later, third-party plugins are planned as sandboxed WASM components (wasmtime + WIT) for providers
(lyrics, metadata, artwork, scrobbling), and theme packs as token files loaded into the `Theme` global.

## Theming

Views read every colour, size and duration from the `Theme` global (`ui/theme.slint`). `Theme.dark`
switches the palette; `Theme.accent` and `Theme.tint` come from the album artwork. The accent is the
cover's most vivid colour; the tint is its dominant one. Both are computed once at scan time.

Keep text out of rounded clips and faded containers. The GL renderer draws `clip: true` with a
`border-radius`, and `opacity < 1` on an element with children, through an offscreen layer that gets
resampled, which blurs text. Rounded clips are only for artwork, and disabled controls change colour
instead of fading.

## Storage

| What | Where (Linux) | Notes |
|---|---|---|
| Settings | `~/.config/lychee/config.toml` | written with user-only permissions (holds the Last.fm session key) |
| Library | `~/.local/share/lychee/library.db` | SQLite (WAL): tracks, artwork colours, playlists, plays, session |
| Scrobble queue | `~/.local/share/lychee/scrobbles.json` | survives restarts while offline |
| Artwork | `~/.cache/lychee/artwork/` | 320 px and 720 px JPEGs per distinct image (MD5 of the bytes) |

On Android all of it is in the app's internal storage (`files/`).

## Testing

- **Core:** queue rules (shuffle keeps the current track, user-queued tracks stay put, repeat modes, moves).
- **Audio:** remix, exact-length resampling, the loudness meter against EBU Tech 3341's reference levels; `examples/decode.rs` and `examples/engine_check.rs` exercise
  every format and a silent gapless hand-over on a real device.
- **Library:** schema, upserts that keep user data (and loudness across tag edits), playlists, LRC parsing,
  accent/tint, fuzzy ranking, and end-to-end scans of generated folders, including loudness measurement.
- **Last.fm:** request signatures and error classification.
- **Tagger:** masks, renaming, case rules, undo, and round trips through FLAC, MP3, Ogg Vorbis, Opus, M4A,
  WAV and AIFF fixtures (every field, pictures, clearing). Also checks that a private ID3 frame survives
  an edit and that a save renames the file and moves its `.lrc`. `examples/tag.rs` prints or edits a file.
- **Lookup:** MusicBrainz JSON parsing, folder-name guesses, duration/title matching and scoring, LRCLIB
  hit selection (offline fixtures). `examples/lookup.rs` runs a live search.
- **Platform:** `examples/mpris_check.rs` registers the MPRIS service for a quick check with `playerctl`.
- **UI:** headless screenshots (`LYCHEE_SCREENSHOT`, see `crates/lychee/src/screenshot.rs`), of the phone
  interface too (`LYCHEE_PHONE_UI=1`, with `phone:` scene steps).
