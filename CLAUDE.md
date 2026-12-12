# CLAUDE.md: working on Lychee

Lychee is a local-library music player for **Linux, Windows, macOS and Android**, written in **Rust**, with a
custom **Slint** UI in the "Flow" design (a phone version of it on Android). These notes are for agents picking
the project up. Read them before changing code: they record decisions the owner made and pitfalls that already
cost time.

## What the owner wants

- **The UI is the point.** The owner finds Strawberry, Clementine and similar players dated. New UI
  must match the Flow look: tokens from `crates/lychee/ui/theme.slint`, shared widgets from
  `ui/widgets.slint`, and generous spacing. Check every UI change with a screenshot (see Testing).
- **A local player, not a streaming service.** Don't add recommendations, "You might also like" rows or
  algorithmic home screens. Factual navigation is fine ("More by {artist}" for albums the user owns,
  Recently Added, play counts).
- **Tag editor = EasyTAG, modernised.** The editor follows EasyTAG's features (multi-file editing,
  scanner masks, renaming, case clean-up, pictures, undo) with Lychee's UX.
- **Last.fm** is a core feature, with its status icon in the bottom-right of the player bar.
- **Licences:** the project is Apache-2.0. Slint is used under its Royalty-free 2.0 licence, which
  requires keeping `AboutSlint` in Settings → About and the "Made with Slint" badge in the README.
- **Branches and delivery:**
  - New work (features and fixes) goes on **`develop`**, where no CI runs (`ci.yml` only runs for `main`
    and pull requests into `main`). When asked to "push", commit on `develop` and push it to `origin`
    (git@github.com:Noffee25/Lychee.git).
  - `main` is what gets released. It only moves when `develop` is merged for a release (see Releasing),
    or when the owner asks for a change there.
  - Commits so far end with a `Co-Authored-By:` trailer for the AI model that wrote them; follow your
    harness's attribution rules. Keep `README.md` and `docs/` current when features change.

## Repository map

```
crates/
  lychee-core      model (Track, Album, ids), the play Queue (shuffle/repeat/play-next), formatting,
                   volume levelling rules (gain.rs: tag parsing, album gain, album/track choice),
                   MD5 (md5.rs: Last.fm signatures and artwork cache keys)
  lychee-audio     Engine: Symphonia decode (+ pure-Rust Opus), remix, per-track gain, rubato resample,
                   rtrb ring buffer, cpal output, gapless hand-over, fades; dsp.rs (equalizer, crossfeed and
                   mono, in the callback); loudness.rs (EBU R128 meter). examples/decode.rs, engine_check.rs
  lychee-library   scanner (walkdir + scoped threads + lofty), SQLite store (db.rs), artwork cache + accent/tint
                   colours, in-memory LibraryIndex + fuzzy search, LRC lyrics, refresh_files()
  lychee-lastfm    Last.fm client and background Scrobbler with an offline queue
  lychee-platform  MPRIS (Linux), SMTC (Windows), Now Playing (macOS, nowplaying.rs), `open()` for URLs and
                   folders, instance.rs (one running Lychee), tray/ (the tray icon: linux.rs picks xembed.rs or
                   sni.rs, x11.rs; win.rs; macos.rs), wayland.rs (xdg-activation), android.rs (JNI to
                   packaging/android's Bridge.java: the media session, permissions, the folder picker). The
                   Windows and macOS backends are type-checked but have never been run here; the Android one has
                   run in an Android 15 emulator.
  lychee-tagger    tag editor engine: lossless read/write (file.rs), EasyTAG masks (mask.rs), clean-up
                   (process.rs), Session with pending edits, undo, saving (session.rs)
  lychee-lookup    MusicBrainz / Cover Art Archive / LRCLIB clients, album guessing and track matching
  lychee           the app: a library (lib.rs: startup, CLI, start_services/start_app, `run()`) with a thin
                   desktop bin (main.rs); Android loads the library (android.rs: android_main, the
                   lifecycle, logcat). src/: app.rs (controller), editor.rs (tag editor page), mini.rs (mini
                   player + XWayland helper), tray.rs (tray drop-down + the Linux `--tray` helper), models.rs
                   (LazyModel), images.rs, palette.rs, lastfm.rs, settings.rs, eq.rs (equalizer presets and
                   curve), dialogs.rs (rfd file dialogs; none on Android), screenshot.rs (headless renders)
                   ui/: app.slint (window, routing, shortcuts), state.slint (AppState/Player/Actions),
                   editor-state.slint (Editor), tray.slint (TrayWindow), theme.slint, widgets.slint,
                   icons.slint, views/*.slint; phone/ (the Android interface: phone.slint is its window,
                   kit.slint the `Phone` global and shared pieces, library, player, sheets, search, settings)
design/            HTML prototypes; the app implements direction D "Flow" and its compact mini player
docs/              features.md (done/planned), architecture.md, tech-stack.md, screenshots/
assets/            desktop file, icons; windows/lychee.ico + lychee.res (from packaging/windows/make-icon.py);
                   macos/lychee.icns (from packaging/macos/make-icns.py), macos/menu-bar.png (the menu-bar
                   template icon, rendered from menu-bar.svg with the command in its comment)
packaging/         linux/install.sh + build-packages.sh, windows/lychee.iss, macos/build-dmg.sh + Info.plist,
                   android/ (AndroidManifest.xml, java/, res/, make-icons.py, build-apk.sh, README.md),
                   release-notes.md, ci-report.sh (writes CI/release results to the status branches)
```

## Build, run, test

- Rust ≥ 1.92 (the toolchain here is 1.99 from Fedora's dnf: no rustup, clippy, rustfmt or extra targets).
- Linux needs the ALSA and fontconfig development files (`alsa-lib-devel fontconfig-devel` /
  `libasound2-dev libfontconfig1-dev`). If they're missing and you can't install packages, a
  `PKG_CONFIG_PATH` directory with hand-written `alsa.pc`/`fontconfig.pc` files pointing at the runtime
  `.so.N` libraries works. `RUST_FONTCONFIG_DLOPEN` breaks the fontique build, so don't use it.
- `cargo build`, `cargo run --release -- [FILES…]` (plays them), `cargo run -- --edit FOLDER` (opens the
  tag editor), `cargo test --workspace` (all tests are offline). The dev profile builds dependencies
  at opt-level 2.
- Code style: `rustfmt.toml` (max_width 120). rustfmt and clippy aren't installed here, so match the
  surrounding style by hand. CI (`.github/workflows/ci.yml`) builds and tests Ubuntu and Windows
  on `main` (not `develop`) with `--locked`, so commit `Cargo.lock`. Clippy is advisory there.
- Handy tools: `cargo run -p lychee-tagger --example tag -- FILE [field=value]…` prints or edits tags;
  `cargo run -p lychee-lookup --example lookup -- "Artist" "Album"` runs a live MusicBrainz search.
- **Type-checking Windows and macOS code on Linux.** Install a throwaway rustup toolchain with the
  `x86_64-pc-windows-gnu`, `aarch64-apple-darwin` and `x86_64-apple-darwin` targets.
  - Set `RUSTUP_HOME` and `CARGO_HOME` to a folder on disk (it's about 1 GB; `target/xcheck` is
    git-ignored), and use its own `CARGO_TARGET_DIR`.
  - Run its `cargo check --workspace --all-targets --target <target>` with `RUSTC` pointing at that
    toolchain's rustc.
  - `CC_<target>`, `CXX_<target>` and `AR_<target>` (dashes as underscores) can point at stub scripts
    that just create their output files, because `check` never links the C parts (SQLite, ring).
  - For the Apple targets, also set `SDKROOT` to any existing folder (so the cc crate doesn't look for
    `xcrun`) and `MACOSX_DEPLOYMENT_TARGET=11.0`. Nothing in the macOS build uses bindgen.
  - Do this before releasing: Windows is only built by CI and the release, macOS and Android only by the
    release.
- **Type-checking Android** works the same way, with the `aarch64-linux-android` target:
  `cargo check -p lychee --target aarch64-linux-android --all-targets`.
  - Slint's Android backend has a build script that compiles a Java helper, so it needs `JAVA_HOME`,
    `ANDROID_HOME`, `ANDROID_JAR` and `ANDROID_D8_JAR`. For `check`, a stub `javac` that answers `-version`
    (with a real-looking version) and creates its output is enough, plus empty `android.jar` and `d8.jar` files.
  - `CC_`/`CXX_`/`AR_aarch64_linux_android` can be the same stub scripts as above.
  - rust-skia downloads its prebuilt Skia for the target, so it needs the network the first time.
- **Building the APK** needs a JDK 17, the Android SDK (platform 35, build-tools 35, an NDK r27 or later) and
  `rustup target add aarch64-linux-android`; then `ANDROID_HOME=… packaging/android/build-apk.sh` (see
  `packaging/android/README.md`). Without `ANDROID_KEYSTORE` it signs with a debug key, which can't update a
  release install.
  - `android.jar` has no `java.lang.invoke.LambdaMetafactory`, so javac needs the build-tools'
    `core-lambda-stubs.jar` on the boot class path for the Java side's lambdas (the script adds it).
  - To try it, an emulator works: `sdkmanager "emulator" "system-images;android-35;google_apis;arm64-v8a"`,
    `avdmanager create avd`, then `emulator -avd NAME -no-window` (no window on the owner's desktop) and drive it
    with `adb shell input tap X Y` / `input keyevent`, `adb exec-out screencap -p`, `uiautomator dump`,
    `dumpsys media_session` / `notification` / `activity services`, and `adb emu gsm call NUMBER` for a call.
    `adb shell input text` types lowercase only: Slint 1.18 maps key codes without Shift (a hardware keyboard
    has the same problem; the on-screen keyboard is fine).
    Set the emulator's media volume to 0 first (`adb shell cmd audio set-volume 3 0`; check it with
    `dumpsys audio`, because `cmd media_session volume --set` reports success and changes nothing): its sound
    comes out of the computer.
- **Release profile:** fat LTO, one codegen unit, and `opt-level = "s"` for the `lychee` crate only. That
  crate is mostly UI code generated from `.slint`; the audio and decoding crates stay at full speed.
  This cut the binary from 53 to 44 MB.

## How the app is put together

- **One controller.** Every Slint callback becomes an `Action` (`app.rs`) and goes through the
  `Dispatcher`, which queues actions so re-entrant callbacks can't cause borrow panics. To add an
  action: add a variant, wire it in `wire_actions!` (or `editor::wire` for the `Editor` global), and add a
  `handle()` arm. Commands for the Ctrl+K palette are `palette::Command` + `App::run_command`.
- **Ticks and threads.** A 50 ms timer dispatches `Action::Tick`, which drains channels: engine events,
  scan progress, Last.fm, media keys, decoded images, editor workers and the mini helper. Slow work (scans,
  tag I/O, network, file dialogs via `rfd`) runs on threads and reports back through channels. Never block
  the UI thread.
- **Pages.** These need a `Page` variant (with a `key`), a `refresh_page` arm, and an
  `if AppState.page == "…": View {}` line in `app.slint`. The right panel is hidden on the editor page.
- **Window sizes** (the minimum is 980×620; check 980, 1199, 1200 and wide windows).
  - **Side panel:** it docks beside the content only when the window is at least 1200 px wide, which
    leaves the content about 630 px. Narrower, it opens as a drawer over the content; clicking beside it
    or pressing Esc closes it.
    - `AppState.panel-docked` is set by the window, and `right-panel` is the saved docked choice.
    - `panel-drawer` isn't saved, and `panel-shown` says whether the panel is visible either way.
    - Open or close it only through `AppState.set-panel`, `toggle-panel` and `toggle-tab`; from Rust that's
      `invoke_set_panel` and friends.
  - **Grids:** Rust builds grid rows, so every grid page computes its own column count with
    `Grid.columns(width)` and reports it through `Actions.set-grid-columns` on `init` and on change.
    There's deliberately no shared column-count property: a stale count from another page once squeezed
    the Genres tiles.
  - **Tag editor:** below 900 px of page width, `EditorPage.compact` makes Scanner and Look up icon-only
    and moves Disc onto its own line.
  - **Sidebar:** its playlist list has no minimum height. With one, the player bar was pushed partly out of
    the smallest window.
- **Sidebar footer and output device.** The sidebar ends with a plain Settings link; scan progress and
  library stats are shown in Settings → Library.
  - The output device is a `Dropdown` in Settings → Audio (`views/audio.slint`) showing
    `AppState.device-choice`, the device chosen there.
  - `device-name` is the device the engine actually opened; it's empty until something plays.
- **Lazy models.** `LazyModel` builds rows on demand, and `refresh()` re-runs the builder. **Builders
  must read live state**: share ids through `Rc<Cell<…>>` (see `NowIds`) and look tracks up in
  `library.index()` at build time. Values captured by value at page-build time go stale. That bug once
  stopped the album page from highlighting the playing song.
- **The tag editor** (`editor.rs`, `EditorCtl`) mirrors a `lychee_tagger::Session` into the `Editor` global.
  - Worker results identify files by *path*, because indices change when files are added or closed.
  - The file list shows each album as a card (`group_bounds` in `editor.rs`: same album tag and folder).
    Every row carries its group's first/last index and label; `after_edit` rebuilds the touched groups as
    they were and are, because an album edit can split or join them.
  - Text inputs reload only when `Editor.generation` changes, never while the user types.
  - `Outcome` tells the app to toast, refresh views after a save, or quit.
  - Saving writes tags, then renames, then calls `Library::refresh_files`, which keeps track ids, likes
    and play counts across renames.
- **Tag writing must stay lossless.** MP3, WAV, AIFF, AAC and MP4 are edited through lofty's
  `SplitTag`/`MergeTag`, so frames the editor doesn't know survive (Serato, PRIV, chapters). The main tag
  is made to match the editor; secondary tags (ID3v1, APE) only get changed fields. The round-trip tests
  in `crates/lychee-tagger/tests` cover seven formats; extend them when you touch `file.rs`.
- **Reading is forgiving, writing is strict.** lofty's default mode rejects a whole file over one
  malformed frame, so reads (tagger and library scanner) retry in `ParsingMode::Relaxed`. The Year field
  is normalised to an ID3v2.4 timestamp before writing ("c. 2006" → "2006", no year → refused), because
  lofty writes free-text dates but can't read them back. Errors shown to the user go through
  `lychee_tagger::io_message`, which turns lofty's generic "failed to write" into the real cause.
- **Online lookups** (`lychee-lookup`):
  - MusicBrainz allows one request per second. `Client` spaces requests by 1.1 s and sends a
    User-Agent with the project URL. Keep one shared `Client`, and never fire requests in a loop
    without it.
  - `matching::guess` reads tags, then folder names ("Artist - Album (1998) [FLAC]"). Folders named
    "Singles", "Misc", etc. aren't albums: those files are looked up song by song.
  - `find_candidates` scores releases on durations, titles, track count and names. A contradicting
    title vetoes a duration-only match.
  - Unit tests use JSON fixtures, never the network.
- **Mini player** (`mini.rs`):
  - On X11, Windows and macOS it is a second Slint window, kept on top.
  - Wayland has no "always on top", so there the app re-launches itself as `lychee --mini-player` on
    XWayland. The parent sends JSON state lines on stdin and gets button words back on stdout; the
    helper quits on EOF.
  - winit sends X11's `_NET_WM_STATE_ABOVE` too early, so `keep_on_top` re-sends it after mapping.
  - On Wayland an app can't un-minimise or focus its own window, so the main window is *hidden* (and
    later re-shown) rather than minimised.
  - Drags start only after a few pixels of movement, and Slint's pointer state is reset after the
    window manager takes over.
  - `LYCHEE_MINI=inprocess|external` forces either mode.
- **Tray icon** (`tray.rs`, `ui/tray.slint`, `lychee-platform/src/tray/`; see `docs/architecture.md`):
  - A click drops down `TrayWindow` next to the icon. Backends report `TrayEvent::Clicked` with the icon's
    rect, the screen's usable area and the scale; `tray::place` does the maths. It closes on focus loss, Esc and
    another click on the icon (`REOPEN_GUARD`: the click that took the focus mustn't reopen it).
  - **Linux:** placing a window needs X11, so a helper, `lychee --tray [--tokens]` on XWayland, owns the icon and
    the drop-down. It gets the mini player's JSON state lines (`MiniState`, with album and duration) and
    answers with `TrayCommand` words. It's restarted up to three times if it quits after "ready".
    `LYCHEE_TRAY=0` turns the tray off.
  - **Which icon:** XEmbed on GNOME. The AppIndicator extension's legacy tray (on by default) sends the click to
    the icon's window as synthetic X events, on button release. Elsewhere it's a StatusNotifierItem: KDE calls
    `Activate` on a single click, GNOME only on a double click, so there it's only the fallback for when the
    legacy tray is off. The XEmbed icon docks again when the tray comes back (the extension is turned off on the
    lock screen).
  - **Never give GNOME Shell a 32-bit (ARGB) tray icon window.** It crashes GNOME Shell 50, and with it the
    Wayland session.
    - Its tray makes the window it embeds an icon in with the icon's visual but no colormap, which fails. Its next
      request on that window raises an X error outside any trap, and GNOME Shell aborts.
    - Its `_NET_SYSTEM_TRAY_VISUAL` check is inverted (`XMatchVisualInfo` returns non-zero on success), so it asks
      for the 24-bit default visual. That keeps icons off the broken path.
    - It fills in behind a 24-bit icon with the panel's colour (the AppIndicator extension passes it), which showed
      as a black square on the owner's transparent top bar.
    - `xembed.rs` cuts the icon's outline (alpha ≥ 50%, drawn opaque) out of the tray's window instead, with a
      SHAPE bounding region (`cut_out`, re-applied on every draw). Only when the tray belongs to the compositing
      manager, i.e. its window id shares the client bits with the `_NET_WM_CM_S0` owner's (`tray_is_compositor`).
  - **winit follows `Focused(true)` with a `CursorMoved`** at the focus event's pointer position. On Xwayland
    that is where the pointer last was over an X11 window, often the drop-down button clicked last time, so that
    button opened hovered. The helper drops that one move (`skip_move`); real moves arrive as their own events.
  - **Slint makes windows early:** the native window exists, hidden, from the event loop's first pass, so a
    `set_position` before the first `show()` only moves it. Mutter then centres it when it maps, because there's
    no USPosition hint. `x11::Display::prepare_drop_down` runs before every map: USPosition, the position,
    `_GTK_FRAME_EXTENTS` (the shadow isn't part of the window) and `_NET_WM_STATE` (above, skip taskbar and
    pager; mutter forgets it while the window is unmapped).
  - **winit says `Focused(false)` when an X11 window maps,** before the focus arrives. Only a focus loss after a
    `Focused(true)` closes the drop-down, or it closes as soon as it opens.
  - **Raising a Wayland main window from the X11 helper:** with `--tokens` the expand button makes an X11 startup
    id (`_NET_STARTUP_INFO` "new:"), which mutter accepts as an xdg-activation token.
    `lychee_platform::wayland::activate` hands it over on winit's own Wayland connection. If the main window
    doesn't exist yet (the Wayland mini player had hidden it), `pending_activation` retries for 3 s. Only make
    tokens for a Wayland main window: a startup sequence nobody completes leaves a busy cursor.
    - `App::wayland` is cached from `poll_tray` as soon as the main window exists. A hidden Wayland window is
      destroyed, so when it was only asked on the expand click (after closing to the tray), the token was dropped.
    - Mutter drops an activation for a surface that has no xdg_toplevel yet, and keeps one for an unmapped window
      until it maps, so `pending_activation` only waits for the window to exist.
  - **Settings → Tray icon** (after Appearance; "Menu bar icon" on a Mac) holds `tray_icon` and `close_to_tray`.
    - Hiding the icon stops the tray and turns closing to the tray off, and its row greys out (`enabled: false`).
    - Closing the main window hides it (`CloseRequestResponse::HideWindow`, `main.rs`) only while
      `App::closes_to_tray`: that also needs a tray that shows the icon. Backends report `TrayEvent::Shown(bool)`
      (the Linux helper says `shown` or `no-tray`), so on GNOME without the extension closing still quits, and
      `AppState.tray-missing` makes Settings say why. The GNOME helper then waits for an XEmbed tray.
    - Linux and Windows have no quit shortcut (Ctrl Q is the side panel), so the drop-down has a close button
      (`Actions.quit`, the helper's `quit`) and "Quit Lychee" is a Ctrl+K palette command (`Command::Quit`). Both go
      through `App::quit`. Tag edits stay pending while the window is in the tray; with unsaved ones `quit` brings
      the main window back with the editor's prompt.
  - **Windows and macOS** run the icon and the drop-down in-process (`Action::TrayDismiss`, `MainFocused`).
    - Windows: `Shell_NotifyIconW` on its own thread, version 4 callbacks, `Shell_NotifyIconGetRect`, the monitor's
      work area and DPI; `TaskbarCreated` re-adds the icon. The drop-down skips the taskbar and asks for Windows
      11's rounded corners.
    - macOS: an `NSStatusItem` with the template `assets/macos/menu-bar.png` (36 px for 18 pt), positions in
      points. The drop-down doesn't take the focus from the app in front, so a global NSEvent monitor reports
      clicks elsewhere; a click on the main window closes it after 100 ms (`FOCUS_SETTLE`).
    - Both type-check but have never run.
- **macOS** has been type-checked but never run.
  - **Shortcuts:** Slint maps `Control` to ⌘ (and `Meta` to ⌃) there, so `@keys(Control + K)` is ⌘K.
    - Labels come from `AppState.mac` (Slint's `Platform.os`) in `.slint`, and from
      `palette::shortcut(mac, other)` in Rust.
    - ⌘Q is Quit in Slint's default menu bar, so the side panel is ⌃⌘S there instead of Ctrl Q.
  - **Quitting:** ⌘Q, Quit in the Dock and logging out end the process inside the event loop, so
    `run_event_loop_until_quit` never returns.
    - `OnExit` in `main.rs`, a winit `CustomApplicationHandler`, runs the shutdown from `exiting`, so the
      session and settings are still saved.
    - It can't cancel the quit, so unsaved tag edits are lost on ⌘Q.
  - **Now Playing** (`lychee-platform/src/nowplaying.rs`) runs on the main thread. It publishes only
    on track, state and seek changes, because macOS keeps the clock running from the playback rate.
  - **Paths:** `directories` gives `~/Library/Application Support/Lychee` and `~/Library/Caches/Lychee`.
  - **Opening files:** Finder's "Open With" doesn't work, because winit 0.30 doesn't pass open-file
    events on. Drag and drop does work.

- **Android** (`android.rs`, `lychee_platform::android`, `packaging/android`, `ui/phone/`; see
  `docs/architecture.md`):
  - **The phone interface** is compiled instead of `app.slint` when the target is Android, or with
    `LYCHEE_PHONE_UI=1` (a separate `CARGO_TARGET_DIR`, e.g. `target/phone`, saves rebuilding the desktop one).
    `build.rs` then sets `cfg(phone_ui)` for the Rust that only the phone has (`Phone.ready`, `phone:` scene steps).
    - It exports the desktop's globals, so the controller drives it unchanged. Phone-only state lives in the
      `Phone` global (`kit.slint`): the lit tab, Now Playing (`player-open`, `player-view`), bottom sheets
      (`sheet`, `sheet-track`, `sheet-album`), dialogs, and the system bars' insets (`safe-*`, `keyboard`).
    - Tabs go through `Actions.open-tab` (`Action::OpenTab`; `Page::Library` is the Library tab). Album grids use
      `Phone.columns(width)` and report it with `Actions.set-grid-columns`, as on the desktop.
    - **Pages exist only once `Phone.ready`** is set (after `set_app` in `lib.rs`). `init` handlers inside
      `AppWindow::new()` run before the callbacks are wired, so a grid's column count reported from there was
      lost and the grid kept the default five columns in tiles sized for two.
    - Back (Android's `Key.Back`, U+F748, or Esc on a desktop) reaches the `keys` FocusScope: it closes the dialog,
      the sheet, search, the lyrics/queue view, Now Playing, then goes back a page, and finally calls
      `Actions.leave-app` (`Bridge.moveToBack`: Lychee keeps playing behind). TextInput ignores U+F700–F7FF, so
      Back bubbles up even from a focused field.
    - The playing marker (`PlayingBadge`, `PlayingBars { moving: false; }`) stands still: an animation redraws the
      whole screen every frame, which costs battery all the while music plays.
    - Lists and scroll views hide their scroll bars (`vertical-scrollbar-policy: always-off`), as on a phone.
    - Phones are held upright (`MainActivity` locks portrait below 600 dp); tablets turn, and wide layouts cap
      their content (`max-width`, centring padding) rather than stretching buttons across the screen.
  - **The process:** android-activity calls `android_main` on a thread of its own, which is Lychee's UI thread.
    - Out of sight (`MainEvent::Pause`) dispatches `Action::Background(true)`: the session is saved at once,
      because Android may end the process later without asking, and the tick slows from 50 ms to 250 ms while
      playing, or 1 s when paused. Java's callbacks wake the loop straight away (`set_waker`).
    - Slint's platform can be set only once per process. When the Activity is destroyed (swiped away from
      Recents), `android_main` returns after `App::shutdown`, and `MainActivity.onDestroy` releases the media
      session and kills the process, so the next launch starts afresh and restores the session.
    - The phone plays at full scale (`settings.volume = 1.0`): the volume keys set Android's media volume.
  - **Java** (`packaging/android/java`, framework APIs only: no AndroidX, Gradle or Kotlin; compiled with
    `-source 8` against `android.jar`). Rust calls `Bridge`'s static methods through the raw JNI table
    (`jni-sys`); they post to Android's main thread and return at once. Java calls back through two native
    methods registered by `lychee_platform::android::init`: media actions (codes in `Bridge.java`) and events
    (music access, the picked folder, All files access). Keep the codes and signatures in step on both sides.
  - **Dark mode:** android-activity's `AndroidApp::config()` keeps the configuration Lychee started with (its
    copy comes from the Activity's first AssetManager), so on every `ConfigChanged` the night mode is asked from
    Java (`Bridge.isNightMode`). Reading `config()` left "System" stuck on the theme Lychee started in.
  - **The notification** (`Media.java`): a `MediaSession` plus a `Notification.MediaStyle` notification,
    colourised with the cover's accent (`MediaControls::set_accent`), with previous, play/pause, next and a heart
    (`set_liked`, `MediaAction::ToggleLike`; Android 13+ shows the session's custom actions instead).
    - Android 13+ draws the cover as the whole player's background (Quick Settings, the lock screen) and takes
      its colours from it, so an album without a cover gets the one the app draws (`Media.placeholder`: the
      album's colour as a diagonal gradient with the note, `res/drawable/art_note.xml`). `Media.seedColor` is
      `seed_color` from `app.rs` in Java; keep the two in step.
    - A restored song doesn't post a notification until it's played (`played`): opening Lychee mustn't leave a
      notification behind.
    - While playing, `PlaybackService` is a `mediaPlayback` foreground service and a partial wake lock is held.
      Paused, it leaves the foreground (`STOP_FOREGROUND_DETACH`), so the notification can be swiped away
      (`MediaButtons` gets the delete intent and stops the service).
      - Post the paused notification *before* `stopForeground`. The other way round, Android sometimes puts back
        the copy it kept from `startForeground` afterwards, and the player stayed on Pause and couldn't be
        dismissed (half the first pauses after a launch in the emulator; Media3 hit the same, androidx/media#192).
      - Android 13+ shows the notification as the shade's player. Swiping that away only hides it (no delete
        intent, the service stays until Android stops it); long-press → Hide cancels it.
    - Android 12+ can refuse to start a foreground service from the background; that's caught and the music
      plays on.
    - Audio focus: a loss pauses, a transient loss pauses and resumes on gain. `ACTION_AUDIO_BECOMING_NOISY`
      (headphones unplugged) pauses.
  - **Files and permissions:** settings, the database and the artwork cache live in the app's internal storage
    (`Paths::in_folder`). `READ_MEDIA_AUDIO` (`READ_EXTERNAL_STORAGE` up to Android 12) only lets an app read
    audio files, so cover images and `.lrc` files next to the songs need "All files access"
    (`MANAGE_EXTERNAL_STORAGE`), which Settings → Library offers ("Cover images and lyrics files").
    - When it's granted, the library is scanned again, and unchanged songs without artwork are read again when
      their folder has an image (`Library::paths_without_artwork`). The switch turns `AppState.all-files-access`
      on itself when tapped, so the controller compares with the last answer it had (`App::all_files_access`).
    - The scanner reads paths, so the system folder picker's tree URI is mapped back to one
      (`MainActivity.folderPath`); folders from cloud providers can't be added (`Action::FolderNotReadable`).
  - **Edge to edge:** the window draws under the status and navigation bars. Slint's Java helper reports the
    safe area (system bars and cutout) and the keyboard; pages pad themselves with `Phone.top`/`Phone.bottom`.
    `Bridge.setLightSystemBars` keeps the status bar icons readable when Lychee's theme differs from the system's.
  - Logs go to logcat: `adb logcat -s lychee` (`RUST_LOG` doesn't reach an app; the filter is `log_filter()`).
- **Playlists.**
  - The sidebar order is stored (`playlists.position`, schema v5); new playlists go to the top.
  - Rows are reordered by dragging anywhere on them (the owner didn't want grip handles): playlist songs,
    queue rows and sidebar playlists use `DragTouch`, a TouchArea that turns a press-and-move of a few
    pixels into a drag and otherwise reports a plain `tapped`. Buttons inside a row (the heart, the queue's
    remove button) sit on top and keep their own clicks. The drag lives in `AppState.drag-kind/-from/-to`;
    rows draw a `DropLine` where it would land, and the move is sent on release. Queue drags stay inside
    their section ("Queued by you" or "Next from").
  - Toasts can carry a button (`show_toast` with `ToastAction::Undo` or `Open`). Undo keeps what to restore
    (`Undo::Playlist` puts a deleted playlist back at its row; `Undo::Songs` restores a playlist's songs).
    Ctrl+Z runs "Undo" outside the tag editor.
  - Adding never duplicates a song in a playlist (`Library::add_to_playlist` returns how many were added);
    auto-named playlists go through `unique_playlist_name`.
- **Volume levelling** (ReplayGain 2.0, −18 LUFS):
  - Gains are read from tags at scan time (any tag in the file; Opus `R128_*` tags are converted and include the
    header output gain, which Lychee's Opus decoder doesn't apply). Songs without tags are measured in the
    background (`Library::measure_loudness`) after every scan and when the setting is turned on.
  - Album gain is used when a neighbour in the queue's play order is from the same album. A measured album's
    gain is the duration-weighted power mean of its songs (within a fraction of a dB of gating the whole album).
  - New measurements change only the pre-loaded song's gain, never the playing one (no jump mid-song); the
    setting changes both at once (`Engine::set_gain` re-decodes from the audible position).
  - The pre-amp (`levelling_preamp`, 0/2/4/6 dB) is added before the peak limit, so it never makes a song
    clip; quiet songs that hit their peak simply stay below the rest. Songs with no loudness data get no
    pre-amp (they play unlevelled, which is usually loud already).
  - `RUST_LOG=lychee=debug,lychee_audio=debug` logs every gain decision.
- **Settings pages.** Settings has sub-pages: Settings → Audio is `Page::Audio` (key `"audio"`, view
  `views/audio.slint`). The Settings page links to it with a `SettingsLink` card (title, what's there, and a
  one-line summary of how it's set up, `AppState.audio-summary`); the sub-page's title is a `SubpageHeader`
  breadcrumb ("Settings › Audio") whose "Settings" leads back. Back/forward work as for any page, and the
  sidebar's Settings link stays lit. A new sub-page follows the same pattern. `Section` takes `has-switch`
  for cards that are one feature (Equalizer, Volume levelling).
- **Equalizer, crossfeed, mono** (Settings → Audio):
  - The equalizer, crossfeed and mono run in the audio callback (`lychee_audio::dsp`), so changes are heard
    within milliseconds; with everything off the callback leaves the samples untouched (bit-exact).
  - `EqDesign::new(bands)` turns band settings into filters: overlapping 1.5-octave peaking filters whose
    gains are solved so the curve passes through every band setting (within 0.1 dB), plus a pre-amp that
    lowers the level by the curve's highest point, so boosts never clip. The graph in Settings draws
    `EqDesign::curve_db` itself (`eq::paths`), so what you see is what plays.
  - Settings keep `eq.preset` (a preset id or `"custom"`) and `eq.custom`. Dragging a band copies the current
    curve into `custom`, switches to it and turns the equalizer on; so does picking a preset.
  - The bands model (`App::eq_bands`) is updated row by row (`set_row_data`): replacing it would rebuild the
    columns under the pointer and end the drag.
  - The graph doesn't take the mouse wheel: it's in the middle of a scrolling page, and Slint only keeps
    a ScrollView's wheel for 800 ms after it scrolled, so scrolling past nudged bands (and made the curve
    Custom).
  - Mono audio (`settings.mono`, near the top of the page) mixes the front left and right, (L + R) / 2, after
    the other effects, so both sides come out identical; it glides in and out over 20 ms. Crossfeed has
    nothing to do on a mono signal (it would only tint it), so the callback fades it out while mono is on and
    the page greys its row out: `Toggle` and `SettingRow` take `enabled: false` for a setting that has no
    effect at the moment.
  - **No crossfade.** It was built (Nov 2026) and then removed at the owner's request; songs always hand over
    gaplessly. Don't add it back unasked. `engine.rs` tests run the decoder without a device
    (`Worker::test_format`).
- **Play turns into Pause.** `Player.source` says what the queue was started from (`App::source`: "album:ID",
  "playlist:ID", "artist:NAME", "songs", "favorites", "history", or ""), saved with the session. List and artist
  pages compare it with `ListHeader.source`; album pages and tiles use the playing track's album instead. Every
  `play_ids`/`enqueue` call names its source. The playing song's row pauses and resumes instead of restarting.
- **One instance** (`lychee_platform::instance`, used in `main.rs` before the library opens):
  - The first Lychee locks `instance.lock` in its data folder and listens on a Unix socket in
    `$XDG_RUNTIME_DIR` (named after a hash of the data folder; Windows: a loopback port and key in
    `instance.port`). A second launch with the lock taken sends its files (`--edit` ones separately) and exits;
    the running app plays them at once (`App::on_launch`, replacing the queue as a fresh start would) or opens
    them in the tag editor. A launch with no files restores the main window.
  - Every `LYCHEE_HOME` is its own instance, so test profiles never reach the owner's running Lychee.
    Screenshot runs skip the check. Without `LYCHEE_HOME`, `cargo run` while the owner's Lychee is open hands
    its files to that one and exits at once.
  - Arguments are made absolute and `file://` URIs decoded (`arg_path`), because the running Lychee has its
    own working directory. The desktop file passes paths (`%F`).
  - `App::shutdown` closes the instance first: requests then go unanswered, and a launch keeps trying the
    lock (for up to 10 s) and starts afresh once the old Lychee has saved and gone, rather than handing its
    files to a player that's quitting.

## Slint pitfalls (1.18, winit + FemtoVG)

- **No text inside rounded clips or faded containers.** FemtoVG draws `clip: true` with a
  `border-radius`, and `opacity < 1` on an element with children, through an offscreen layer. The
  layer is resampled at fractional positions, so text comes out blurry. This made the tag editor and
  dialogs look out of focus.
  - Only put images in rounded clips (e.g. `Cover`).
  - Show disabled states with colours (see `PillButton`, `FieldInput`).
  - Let `ListView`/`ScrollView` clip themselves (rectangular) and inset them inside rounded cards.
- **FemtoVG draws images without mipmaps.** An image drawn at less than half its size skips pixels, and a
  detailed cover sparkles with moiré (the 720 px cover in the drop-down's 64 px box did).
  - Covers with a fixed size come from `ImageCache` scaled to it in physical pixels (`images::Size`, Lanczos3).
    `Size::SONG_ROW` and the rest name the sizes in the `.slint` files: change a cover's size there and its
    constant together. Album tiles, whose width follows the window, use the 320 px thumbnail as it is.
  - `Player.now.small-cover` is the now-playing cover at the size this window's player bar, mini player or
    drop-down draws it (`for_players` passes the size); `cover` is the side panel's.
  - The phone interface draws the same models at its own sizes, so `images.rs` has a second table for
    `cfg(phone_ui)` (Skia samples without mipmaps too). Its sheets show an album page's cover through
    `AppState.album.small-cover` (`Size::SHEET`), not the 300 px header.
  - A window only knows its scale factor once it's up. The main app compares it on every tick
    (`ImageCache::set_scale`, then `rescale_covers`). The Linux helpers' windows have a `scale-factor` property
    (`1px / 1phx`) whose `changed` handler scales the cover again: the first state line can arrive before the
    window exists, and a paused player sends no more.
- `color` and `row` can't be used as property names. Use names like `bar-color`, `tiles`, `track`.
- Add `cross-axis-alignment: center` to `HorizontalLayout`s, or icons and text sit off-centre.
- Ids inside `if`/`for` aren't visible outside them. Use a small component with its own `changed`/`init`
  handlers (e.g. `LyricsBox`), or `init => { self.focus(); }`.
- Use `content-x/y/width/height` (`viewport-*` is deprecated) and `transform-rotation`.
- Binding loops: a label sized by its text can't depend on a value derived from a sibling's layout
  width. Store such values from pointer events instead (see `SeekBar.hover-fraction`).
- Columns with stretch factors need `preferred-width: 0px; min-width: 0px`, or long text squeezes
  neighbours.
- `Segmented`/`Toggle`/`CheckChip` set their own `selected`/`checked`, so bind them to globals with `<=>`.
- Group elements that share a condition under one `if` (a half-drawn player bar was reported once).
- Keyboard shortcuts are `KeyBinding`s on the window-level `FocusScope` (`keys` in `app.slint`). Dialogs
  take focus on `init`, and `app.slint` refocuses `keys` when editor dialogs close.
- `IconButton` shows a tooltip only when `tooltip` isn't empty. Tooltips misplace themselves in tiny
  windows, so the mini player has none.
- std widgets use the `fluent` style (`build.rs`); `Palette.color-scheme` follows `Theme.dark`.
- `slint::set_xdg_app_id` only works after the first window is created and before it's shown.
  - Called earlier, it fails with `NoPlatform`, because Slint has no platform yet. The Wayland
    window then has no app id, and GNOME shows a generic icon called "Unknown" instead of
    matching `lychee.desktop`.
  - Check it in a nested mutter with `WAYLAND_DEBUG=1`: look for `xdg_toplevel…set_app_id("lychee")`.
- A component's root can't refer to `parent` (place such elements where they're used, see `DropLine`), and a
  component must be declared before the first component that uses it.
- An element that has a width or height but no `x`/`y`, and isn't in a layout, is *centred* in its
  parent. Overlays need `x: 0px; y: 0px;`: without them the side panel drawer sat 42 px too low.
- An element outside a layout with no size of its own fills its parent. A floating `Bubble` needs
  `width: self.preferred-width; height: self.preferred-height;` (the equalizer's value bubble covered the
  whole band column without it).
- `Path` keeps its viewbox's aspect ratio unless it has `fit: fill` (the equalizer curve uses a 1000 × 1000
  viewbox stretched over the graph).
- Don't put icons in empty states. The owner had them all removed, and a `VerticalLayout` puts a
  fixed-size `Image` at the left edge rather than centring it.
- **Continuous animation redraws the whole window every frame** (FemtoVG has no partial rendering).
  - `PlayingBars` reads `animation-tick()` only while `moving` (music is playing).
  - Measured in a nested mutter, the moving bars roughly doubled the app's CPU use in a maximised
    2560×1440 window, from about 2% to 4% of a core. That was at about 20 frames a second; a real
    60 Hz or faster display costs more.
  - Don't add always-running animations. A 30-a-second `Timer` instead of `animation-tick()` froze
    the window in the nested mutter (see Testing).
- `PillButton.other-text` reserves room for a second label (Play/Pause), so switching labels doesn't
  shift the buttons beside it.
- **Wrapped text inside an `if` whose root is a layout** (`if x: Row { … }` with a hint that wraps, or
  `if x: VerticalLayout { Text { wrap: word-wrap; } }`) is measured at its unwrapped width, so the layout around
  it comes out a line short and the text runs out of its card. Wrapped text directly in an `if`
  (`if x: Text { wrap: word-wrap; }`) and in rows that aren't conditional is measured right. Keep such rows
  unconditional and change their texts with the state (the phone's Last.fm card), or keep their text to one line.
- **`init` handlers run inside the component's `new()`**, before Rust has wired any callbacks or set any
  property. A callback invoked from `init` there does nothing. Gate such elements behind a flag Rust sets
  afterwards (`Phone.ready`).
- `alignment: start` (or `center`) in a layout gives every child its *preferred* size; it doesn't stretch them.
  To let buttons grow up to a limit, leave the default stretch and give them a `max-width` (the leftover space
  then goes at the end), or compute the padding (`Math.max(Phone.side, (root.width - 520px) / 2)`).

## Testing and checking your work

- **Headless screenshots** (Slint software renderer). Use `LYCHEE_HOME` to keep config and library out
  of your real profile:
  `LYCHEE_HOME=/tmp/home LYCHEE_SCREENSHOT=out.png LYCHEE_SCREENSHOT_SCENE="add-folder:/path/Music;album:Some Album" cargo run`
  - Scene steps are `;`-separated (see `App::run_scene` and `screenshot.rs`):
    - pages: `page:`, `album:`, `artist:`
    - playback: `play-album:`, `track:N`, `seek:MS`, `pause`
    - UI: `palette:`, `tab:`, `theme:N` (mode), `look:ID` (theme), `art-colours:0|1`, `levelling:0|1`, `preamp:N`
      (0–3 = 0/+2/+4/+6 dB), `like`,
      `queue:`, `toast:`, `tray:0|1` (the icon), `close-to-tray:0|1`
    - audio (`page:audio` shows Settings → Audio): `eq:ID` (a preset id from `eq.rs`, or `off`), `eq-band:N=DB`,
      `mono:0|1`, `crossfeed:0|1|2|3`
    - library: `add-folder:`, `like-album:`
    - tag editor album picker: `album-picker:QUERY` (opens it), `album-picker-toggle:0,2`, `album-picker-add`
    - playlists: `make-playlist:Name=Album,Album`, `open-playlist:Name`, `playlist-cmd:what,Name` (the
      `Actions.playlist-command` words: `sort-title`, `dedupe`, `delete`…), `playlist-move:from,to`,
      `drag:kind,from,to` (a drag in progress: `playlist`, `queue` or `nav`), `save-queue`, `toast-action`
    - tag editor: `edit-album:`, `editor-open:PATH`, `editor-select:0,1`, `editor-tab:`,
      `editor-field:id=value`, `editor-more`, `editor-scanner:N` (3 = artists, 4 = genres), `editor-artists-style:N`,
      `editor-artists-commas-only:0|1`,
      `editor-mask:`, `editor-scanner-apply`, `editor-lookup`,
      `editor-lookup-apply`, `editor-save`, `editor-quit`
    - waiting: `wait:MS`, to let threads and network finish
  - Extras: `LYCHEE_SCREENSHOT_SIZE=WxH`, `LYCHEE_SCREENSHOT_HOVER=x,y` (hover states), `LYCHEE_SCREENSHOT_CLICK=x,y`
    (one click, e.g. to open a dropdown), `LYCHEE_SCREENSHOT_DRAG=x1,y1,x2,y2[,hold]` (a real press, move and
    release, e.g. dragging a row; `hold` keeps the button down),
    `LYCHEE_SCREENSHOT_MINI=mini.png`, and `LYCHEE_SCREENSHOT_MINI_CLICKS="x,y;x,y"`.
  - Scenes that play music use the real audio device. Set `muted = true` in the `LYCHEE_HOME` profile's
    `config.toml` first, or the owner hears it.
  - **The phone interface:** build with `LYCHEE_PHONE_UI=1 CARGO_TARGET_DIR=target/phone cargo build -p lychee` and
    run `target/phone/debug/lychee` with the same variables. A phone-sized shot:
    `LYCHEE_SCREENSHOT_SIZE=824x1830 LYCHEE_SCREENSHOT_SCALE=2 LYCHEE_SCREENSHOT_INSETS=32,24` (a 412 × 915 dp
    screen at 2×, with a 32 px status bar and a 24 px gesture bar faked through `Phone.fake-top/-bottom`).
    - `phone:` scene steps: `phone:player` (Now Playing; `phone:player=lyrics` or `=queue`), `phone:tab=songs`,
      `phone:sheet=track:N` (the Nth song of the open album, or of the song list), `phone:sheet=album` (the open
      album or the first in the grid), `phone:sheet=now`, `phone:sheet=add` (add the playing song to a playlist),
      `phone:dialog=new-playlist`, `phone:access` (the welcome screen asking for music access; `=0` hides it).
    - `LYCHEE_SCREENSHOT_CLICK`/`HOVER`/`DRAG` take *logical* coordinates (dp), not the image's pixels.
  - The software renderer can't show FemtoVG issues (layers and blur), rounded clipping, or compositor
    behaviour.
- **Real compositor tests without touching the owner's desktop.** Run a nested headless mutter:
  `dbus-run-session` then `mutter --headless --wayland --virtual-monitor 1280x800 --wayland-display=NAME`.
  It also starts Xwayland, so pass its XAUTHORITY to X clients.
  - Drive it with `org.gnome.Mutter.RemoteDesktop` on the private bus (pointer and keys) and capture
    frames with `org.gnome.Mutter.ScreenCast`.
  - A new ScreenCast consumer's first buffer can be stale: it can show the screen from much earlier.
    Record with `cursor-mode` 1 (embedded), keep a later buffer, and nudge the pointer meanwhile so a fresh
    frame is produced. Otherwise screenshots contradict the app's actual state.
  - Observe with `RUST_LOG=lychee=debug` (every action is logged), MPRIS on the private bus,
    `WAYLAND_DEBUG=1` and `xprop`.
  - Count frames with `WAYLAND_DEBUG=client`. Each frame logs `wl_surface#N.commit()` twice for the
    main surface; the title-bar subsurfaces are other numbers.
  - Frame rates there are unreliable. With the NVIDIA driver, the app's vsynced frames (wp_fifo_v1
    and commit-timing) are sometimes held until something else redraws, such as the title bar or the
    pointer.
    - Continuous animation averaged about 20 frames a second, with stalls of up to a second.
    - A 30-a-second timer stalled until the pointer moved.
    - The title bar is redrawn once a second during playback, which ends the shorter stalls.
    - Nobody has checked whether a real desktop does the same.
  - Never inject input into or open windows on the owner's live session (DISPLAY=:0 / wayland-0).
  - To test a second launch (single instance), start it with the nested app's own environment (read
    `/proc/PID/environ`: the nested display, the private bus and the same `LYCHEE_HOME`), so that if it
    doesn't hand over it opens in the nested session, not on the owner's desktop.
  - MPRIS `SetPosition` on the private bus jumps near the end of a song, which is how gapless hand-overs
    are timed: the next title should arrive right at the old song's end.
- **A nested GNOME Shell** is needed for anything in the top bar (the tray icon). Use the same approach, with a
  fully private profile.
  - Start it with `env -i` and private `HOME`/`XDG_*` folders, under `dbus-run-session`:
    `gnome-shell --headless --wayland --virtual-monitor 1280x800 --wayland-display=NAME`.
  - Before that, enable two extensions with `gsettings` (and set `disable-user-extensions false`):
    - a copy of the AppIndicator extension in the private `~/.local/share/gnome-shell/extensions`;
    - a five-line test extension whose `enable()` sets `global.context.unsafe_mode = true`. Unsafe mode opens
      `org.gnome.Shell.Eval` and `org.gnome.Shell.Screenshot` on the private bus.
  - Input goes through Eval: `global.stage.context.get_backend().get_default_seat().create_virtual_device(…)`,
    then `notify_absolute_motion`, `notify_button` and `notify_keyval`.
  - Windows can be read through Eval as well: `global.get_window_actors()` → `meta_window` (`get_frame_rect()`,
    `has_focus()`, `minimized`), and `Shell.WindowTracker.get_default().get_startup_sequences()` for
    activation tokens.
  - Gotchas:
    - A fresh shell starts in the Activities overview, and it can come back when the first window maps: run
      `Main.overview.hide()` once the app's window is up.
    - The nested top bar is black, which hides a black square around a tray icon. After the icon docks, give the
      panel a colour (`Main.panel.set_style('background-color: #c8a0d0')`); the extension reads the panel's colour
      only when it starts.
    - A new virtual device's first event is lost, so move the pointer once before the first click.
    - `notify_discrete_scroll` works, but the page lags behind it (the frame stalls above). Nudge the pointer and
      wait until a screenshot stops changing before clicking, or the click lands on another row.
  - Kill only what runs with the private bus or the test `LYCHEE_HOME` (check `/proc/PID/environ`). A
    `pgrep -f` pattern also matches the shell that runs it.
- **Checking covers.** A cover with fine rings or stripes (made with ImageMagick's `-fx`) shows aliasing at once.
  - To tell whether a cover is drawn 1:1, compare a crop of it with the cache's thumbnail scaled down
    (`magick THUMB.jpg -filter Lanczos -resize NxN`, then `magick compare -metric RMSE`). Matching is under 0.01.
  - Test the X11 helpers at another scale with `WINIT_X11_SCALE_FACTOR=2`. `SLINT_SCALE_FACTOR` doesn't reach
    winit, and it cut the drop-down's window off.
- Test fixtures: `crates/lychee-tagger/tests/fixtures` (tiny silent files in seven formats); the
  library test writes WAVs on the fly. Make larger test media with ffmpeg in a temp dir, never in the repo.

## Environment notes (owner's machine)

- Fedora 44, GNOME on Wayland, Xwayland at `DISPLAY=:0`. ffmpeg, ImageMagick (`magick`), xprop, mutter
  and gdbus are installed; Xvfb, xdotool and gh are not.
- `~/.ssh/known_hosts` had no github.com entry. Pushing worked with a temporary known_hosts built from
  <https://api.github.com/meta> (check the fingerprints against GitHub's published ones) passed through
  `GIT_SSH_COMMAND="ssh -o UserKnownHostsFile=… -o StrictHostKeyChecking=yes"`. Don't edit `~/.ssh`.
- Agents here have SSH git access but no GitHub API credentials (no `gh`), so CI and release runs report
  to branches. Read them with
  `git fetch origin status/ci && git show FETCH_HEAD:STATUS.md`; use `status/release` for releases.
  - The report (`packaging/ci-report.sh`) comes from GitHub's jobs API: every job's result, and for
    failed jobs only, the failed step, the `##[error]` lines and the log leading up to the last error.
    Passing jobs get no log, so clippy warnings never show up there.
  - Check the commit line: the branch holds only the latest run. If a report is missing or stale,
    ask the owner for the run's Report job log.
- The owner wants the workflows kept small: no retry wrappers or extra test matrices. A runner's network
  outage (e.g. apt "Temporary failure resolving") is waited out and re-run, not scripted around.
- Workflow tokens are read-only in this repo. Publish declares `contents: write`; the Report jobs declare
  `contents: write` and `actions: read`.

## Releasing

1. On `develop`: bump `version` in the root `Cargo.toml` (`[workspace.package]`), update
   `packaging/release-notes.md` (its file names include the version), commit and push.
2. Merge `develop` into `main`: `git switch main && git merge --ff-only develop && git push origin main`.
   Then wait for `status/ci` to report success: that is the first real Windows build of new code.
   macOS isn't in CI, so the release is its first build unless the owner has tried `develop` on a Mac.
3. `git tag vX.Y.Z && git push origin vX.Y.Z`. `.github/workflows/release.yml` then builds:
   - on Ubuntu 22.04 (glibc 2.35): the `.deb`, `.rpm` and `.tar.xz` with `install.sh`;
   - on Windows: the Inno Setup installer and a portable zip;
   - on macOS: both architectures, joined into a universal `Lychee.app` in `Lychee-X.Y.Z-macos.dmg`
     (`packaging/macos/build-dmg.sh`);
   - on Ubuntu: `Lychee-X.Y.Z-android.apk` (`packaging/android/build-apk.sh`, 64-bit ARM), signed with the
     release key from the `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS` and
     `ANDROID_KEY_PASSWORD` secrets. Without them the job fails on purpose: an APK signed with any other key
     could never be updated by the next one.

   It publishes them with `SHA256SUMS.txt` as a GitHub release and reports to `status/release`.
4. Packaging notes:
   - Linux packages declare the libraries Lychee `dlopen`s (Wayland, X11, xkbcommon, EGL/GL), which no
     scanner can detect. Keep them in sync with `install.sh`'s list.
   - On Windows the C runtime is static (`.cargo/config.toml`), so there's nothing to redistribute. The
     exe icon is linked from `assets/windows/lychee.res`; `LYCHEE_NO_EXE_ICON=1` skips it.
   - The macOS app is signed ad hoc, not with a Developer ID, so on first launch Gatekeeper asks people
     to choose "Open Anyway" (the release notes explain how). Notarising would need an Apple Developer
     account and signing secrets.
   - Keep `MACOSX_DEPLOYMENT_TARGET` (`release.yml`) and `LSMinimumSystemVersion` (`Info.plist`) at the
     same version (11.0). The bundle id is `io.github.noffee25.lychee`.
   - macOS icons sit on a rounded tile, or recent macOS shows them in a grey square:
     `packaging/macos/make-icns.py` composes it from the logo.
   - Android: the version code is `major * 10000 + minor * 100 + patch` (Android refuses an update with a lower
     one). `release.yml` pins the NDK (`NDK_VERSION`), the platform and the build-tools (`ANDROID_PLATFORM`,
     `ANDROID_BUILD_TOOLS_VERSION`, which `build-apk.sh` and Slint's build script read; without them both take the
     newest installed, and GitHub's runners have several). minSdk 26 (Android 8, for AAudio) and targetSdk 35
     are set in `build-apk.sh`. Shared libraries are linked for 16 KB pages. Never lose or replace the release
     keystore: people would have to uninstall Lychee (and lose its library) to install the next version.
   - `hdiutil create` sometimes fails on GitHub's macOS runners ("Resource busy"); re-run the job. "No space
     left on device" is a different failure: hdiutil gives an image the source folder's file system (APFS on
     the runners), and such images can come out too small. That stopped the first 0.1.2 build, so
     `build-dmg.sh` asks for HFS+ (`-fs HFS+`).
5. If a job fails, nothing is published: Publish needs all four builds.
   - If the cause is outside the code (a runner's network, for example), the owner can click *Re-run
     failed jobs*.
   - Or delete the tag (`git push origin :refs/tags/vX.Y.Z`), tag the fixed commit and push the tag again.

## Dependencies

The owner asked for a lean dependency tree that loses no features. The Linux build compiles about
457 crates (it was 512); `Cargo.lock` also lists crates for other platforms (Android's Slint backend and Skia,
web). Decisions so far:
- **Removed:**
  - Slint's `image-default-formats` (it pulled in an AV1 *encoder* and EXR); the `image` crate keeps
    jpeg/png/webp/gif/bmp/tiff.
  - `md-5` (replaced by `lychee_core::md5`, checked against RFC 1321 and the old crate's output);
  - `ebur128` was never added: `lychee_audio::loudness` implements BS.1770 (it would have brought three crates,
    one a second `bitflags`). It matched the crate to 0.0001 LU on FLAC, MP3, Opus, mono and 5.1 test files;
  - `ksni` and `tray-icon` were never added: the tray icon uses x11rb, zbus and wayland-client (already there
    through Slint and mpris-server), `windows` and `objc2-app-kit`. tray-icon would have brought GTK on Linux, and
    GNOME activates a StatusNotifierItem (all ksni does) only on a double click;
  - `rayon` (scoped threads in `parallel_filter_map`);
  - `open` (`lychee_platform::open`);
  - `tracing-subscriber`'s `env-filter` (`Targets` parses the same `RUST_LOG` syntax);
  - several unused declarations.
- **Downgraded / unified:** `mpris-server` 0.10, which uses zbus 5 like Slint, so there's one D-Bus stack
  instead of two; `toml` 1.x, which shares its parser with the build tools.
- **Kept on purpose:**
  - `rfd` for its zenity fallback when there's no desktop portal;
  - Slint's `renderer-software`, its fallback when OpenGL fails (VMs, broken drivers);
  - `accessibility`;
  - winit's `sctk-adwaita`, which draws title bars on GNOME;
  - the rustls/ring TLS stack.
- **macOS:** the `objc2-*` framework crates are used with default features off, because their defaults
  pull in all of AVFoundation. They're the same objc2 0.6 generation Slint, cpal and rfd use.
- **Android:** Slint's `backend-android-activity-06` (Skia) replaces winit/FemtoVG there, and `rfd` isn't built.
  The JNI calls use `jni-sys` and `ndk-context`, which the `ndk` crate already brings (the `jni` crate wasn't
  needed). The Java side uses framework APIs only, so there's no AndroidX or Gradle.
- Check new dependencies with `cargo tree -p lychee --target x86_64-unknown-linux-gnu -e normal,build`
  (or `--target aarch64-apple-darwin`).
  `cargo tree -d` finds duplicate versions, and `--prune <crate>` shows what a dependency costs.

## Status and next steps

Done and planned work is tracked in `docs/features.md`. Notable gaps:
- Windows type-checks and CI builds it, but nobody has run it on a real Windows machine yet.
- macOS type-checks (Apple silicon and Intel) and the release workflow packages it, but it hasn't been run
  on a Mac yet. The owner has a Mac to try it on. Gaps: no "Open With" from Finder, and ⌘Q can't ask
  about unsaved tag edits.
- EasyTAG features not done yet: playlist generator, loading file names from a text file, ID3v2.3/2.4
  conversion, stripping tags.
- The tray icon was tested in a nested GNOME Shell only (XEmbed and the StatusNotifierItem fallback). KDE and
  other panels, Windows and macOS haven't seen it yet.
- Android: the APK has been built (on a Mac) and run in an Android 15 emulator: the welcome screen and the
  permission prompt, scanning, playback, the notification and its buttons, the lock screen, playing in the
  background and with the screen off, media keys, a phone call pausing and resuming, Back, swiping Lychee away
  from Recents, relaunching, dark mode, All files access (covers and `.lrc` lyrics), the folder picker, the
  portrait lock and the Last.fm key dialog with the on-screen keyboard. It hasn't run on a real phone yet.
  Gaps: no tag editor on the phone, no Android Auto (it needs a media browser service), no dragging to reorder
  the queue, 64-bit ARM only in releases.
- Also planned: AcoustID fingerprints and live folder watching. Volume levelling could later write its
  measurements into files' ReplayGain tags from the tag editor.
