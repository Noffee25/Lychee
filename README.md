<p align="center"><img src="assets/icons/lychee-256.png" width="96" alt="Lychee logo"></p>

<h1 align="center">Lychee</h1>

<p align="center">A modern, beautiful music player for your own library on <b>Linux</b>, <b>Windows</b>, <b>macOS</b> and <b>Android</b>, written in <b>Rust</b>.</p>

![Lychee: album page](docs/screenshots/album.jpg)

> **Status: v0.1 (early).** Playback, the library, the Flow interface, Last.fm scrobbling and the tag
> editor with online lookups work.
> See [`docs/features.md`](docs/features.md) for what is done and what comes next.

## Features

- **Plays essentially anything:** MP3, FLAC (up to 24-bit/192 kHz), WAV, AIFF, ALAC, AAC/M4A, Ogg Vorbis, Opus, CAF and MKV/WebM audio. Decoding is pure Rust.
- **Gapless playback.** High-quality resampling when your device's rate differs from the file's. Clickless pause, seek and volume.
- **Volume levelling.** Every song plays at about the same loudness, using ReplayGain tags where your files have them and measuring the rest (EBU R128) in the background. Albums keep their own dynamics, and a pre-amp of up to +6 dB makes everything louder if you prefer.
- **Equalizer, crossfeed and mono audio** (Settings → Audio). A ten-band equalizer with presets and a curve you drag into shape; it makes room for its boosts so they never distort. Headphone crossfeed takes the edge off songs mixed hard left and right, and mono audio plays left and right together on both sides, for listening with one earbud.
- **Fast library.** Parallel scanning, incremental rescans, embedded or folder artwork, and compilations grouped as "Various Artists". Browse Albums, Artists, Songs, Genres (several per song, with spellings like "Hip-Hop" and "Hip Hop" merged), Recently Added and Recently Played.
- **The Flow interface.** A three-pane layout, album pages tinted with the colors of their artwork, and a Queue / Lyrics / Details side panel. Eleven colour themes, including Catppuccin, Tokyo Night, Gruvbox and Rosé Pine, with separate dark and light picks that can follow the system.
- **Command palette (Ctrl+K).** Fuzzy-search your whole library and run any command from the keyboard.
- **Synced lyrics** from `.lrc` files next to your music or embedded in the file. Click a line to jump to it.
- **Queue and playlists.** Play next, add to queue, Favorites, and playlists with cover mosaics. Drag songs and playlists into order, save the queue as a playlist, sort a playlist once or clear out duplicates, and undo deletes and removals from the toast (or Ctrl+Z).
- **Last.fm scrobbling.** Sign in through the browser, send "now playing" updates, scrobble with an offline queue, and optionally love tracks you favorite. A status icon sits in the bottom-right corner.
- **Tag editor, modelled on EasyTAG.** Pick several albums from your library to edit together, or open a folder.
  Edit many files at once (mixed values show as "Multiple values"),
  number tracks, edit artwork and lyrics, and undo anything. Its scanner fills tags from file names
  (`%n - %t`), renames files from tags, cleans up text (Title Case, underscores, spaces) and writes artist
  credits one way ("A ft. B", "A, B" and "A; B" all become "A feat. B"). Changes are
  kept as pending until you save, and frames the editor doesn't know (Serato, private ID3 frames) survive.
- **Online lookup.** Lychee works out which album a folder holds from its tags or folder name ("Artist -
  Album (1998)"), finds it on MusicBrainz and matches each file to its track by duration and title. It
  then fills in what's missing (or replaces everything), plus the cover from the Cover Art Archive and
  synced lyrics from LRCLIB.
- **Mini player (Ctrl+M, ⌘M on a Mac).** A compact bar that stays on top. On Wayland, which has no "always on top",
  it runs through XWayland so it can.
- **Tray icon.** Lychee's icon sits in the top bar, the menu bar on a Mac or the notification area on Windows.
  Click it and a small player drops down with the cover, the song, a seek bar and the playback buttons, plus
  buttons that bring back the full window or quit Lychee. Settings can hide the icon, or close to the tray:
  closing the window then keeps the music playing until you quit from the drop-down or with "Quit Lychee" in the
  command palette (⌘Q on a Mac). GNOME shows tray
  icons only with the [AppIndicator extension](https://extensions.gnome.org/extension/615/appindicator-support/)
  (Ubuntu ships it); KDE and most other desktops show them out of the box.
- **Desktop integration.** MPRIS on Linux (media keys, GNOME/KDE media controls, `playerctl`), System Media Transport Controls on Windows, and Now Playing on macOS (media keys, Control Center). Drag and drop files to play them, or pass them on the command line. "Open with Lychee" while it's running plays the files in the open window instead of starting a second Lychee.
- **Remembers where you were.** On restart, Lychee restores your queue, the track you were on and its position.
- **Lychee for Android.** The same player on your phone, laid out for touch: Albums, Artists, Songs and Library tabs
  with a mini player above them, a full-screen Now Playing tinted with the cover's colours (swipe the cover sideways to
  skip, or down to close it), synced lyrics, the queue, and a sheet of actions for every song and album (tap "⋯" or hold
  a row). Volume levelling, the equalizer, crossfeed, mono audio, playlists, Favorites and Last.fm all come along. Music
  keeps playing in the background, with a notification in the album's colours (cover, previous, play/pause, next and ♥),
  controls on the lock screen and in Quick Settings, and Bluetooth, headset and watch buttons. Lychee pauses when
  headphones are unplugged or a call comes in, and follows the system's dark mode.

| Albums | Songs and lyrics |
|---|---|
| ![Albums](docs/screenshots/albums.jpg) | ![Songs and synced lyrics](docs/screenshots/lyrics.jpg) |
| **Command palette** | **Light theme** |
| ![Command palette](docs/screenshots/palette.jpg) | ![Light theme](docs/screenshots/light.jpg) |
| **Tag editor** | **Online lookup** |
| ![Tag editor](docs/screenshots/editor.jpg) | ![Online lookup](docs/screenshots/editor-lookup.jpg) |

Mini player: ![Mini player](docs/screenshots/mini.png)

On Android: Albums, an album, Now Playing and its lyrics.

![Lychee on Android](docs/screenshots/android.jpg)

*(Screenshots are rendered headlessly with Slint's software renderer; the real app draws artwork with rounded corners.)*

## Install

Download the latest version from the [Releases page](https://github.com/Noffee25/Lychee/releases/latest):

- **Fedora** (and openSUSE, RHEL): double-click `lychee-….x86_64.rpm` to install it with GNOME Software, or
  run `sudo dnf install ./lychee-….x86_64.rpm`. dnf pulls in the libraries Lychee uses.
- **Windows 10/11:** `…-windows-x64-setup.exe` installs Lychee, with no admin rights needed; the
  `…-portable.zip` runs without installing. Nothing else is needed.
- **macOS 11 or newer** (Apple silicon and Intel): open `Lychee-…-macos.dmg` and drag Lychee into
  Applications. Lychee isn't notarised by Apple, so the first time you open it macOS says it can't
  check it for malware: click **Done**, open **System Settings → Privacy & Security**, and click
  **Open Anyway** next to the message about Lychee. Or, in Terminal:
  `xattr -dr com.apple.quarantine /Applications/Lychee.app`.
- **Android 8 or newer** (64-bit ARM, which is nearly every phone and tablet since 2017): download
  `Lychee-…-android.apk` on the phone and open it. The first time, Android asks you to allow your browser (or file
  manager) to install apps. Lychee then asks to read your music and scans the Music folder; add other folders in
  Settings → Library. A new version installs over the old one and keeps your library.
- **Ubuntu / Debian:** `sudo apt install ./lychee_…_amd64.deb`.
- **Any other Linux:** unpack `lychee-…-linux-x86_64.tar.xz` and run `./install.sh`. It installs missing
  libraries with apt, dnf, zypper or pacman, then Lychee for your user (`--system` for everyone,
  `--uninstall` to remove it, `--dry-run` to see what it would do).

## Building

You need **Rust 1.92 or newer** and a C compiler (SQLite is built from source).

**Linux** additionally needs the ALSA and fontconfig development files:

```sh
# Fedora
sudo dnf install gcc alsa-lib-devel fontconfig-devel
# Debian / Ubuntu
sudo apt install build-essential libasound2-dev libfontconfig1-dev
# Arch
sudo pacman -S base-devel alsa-lib fontconfig
```

**Windows** needs the MSVC build tools (Visual Studio "Desktop development with C++").

**macOS** needs Apple's command line tools (`xcode-select --install`). To make the app and the disk
image as well: `cargo build --release`, then
`packaging/macos/build-dmg.sh 0.0.0 dist target/release/lychee` (it writes `dist/Lychee-0.0.0-macos.dmg`).

**Android** needs a JDK (17 or newer), the Android SDK's build tools and platform 35, the NDK, and Rust's
`aarch64-linux-android` target. `packaging/android/build-apk.sh` then builds `target/android/Lychee-….apk`; see
[`packaging/android/README.md`](packaging/android/README.md).

Then:

```sh
cargo run --release
# or play files and folders straight away:
cargo run --release -- ~/Music/Some\ Album
# or open them in the tag editor:
cargo run --release -- --edit ~/Music/Some\ Album
```

On first start, add your music folder. Lychee scans it in the background.

**Releases** are built by `.github/workflows/release.yml` when a `v*` tag is pushed. It builds the
`.deb`, `.rpm` and `.tar.xz` on Ubuntu 22.04 (via `packaging/linux/build-packages.sh`), and the Inno
Setup installer and portable zip on Windows (`packaging/windows/lychee.iss`), and a universal macOS
app in a disk image (`packaging/macos/build-dmg.sh`), and the Android APK (`packaging/android/build-apk.sh`).

### Last.fm

Scrobbling uses the Last.fm API, which requires an API account (free, takes a minute at
<https://www.last.fm/api/account/create>). Either:

- **build it in:** set `LYCHEE_LASTFM_API_KEY` and `LYCHEE_LASTFM_API_SECRET` when compiling, or
- **enter it in the app:** Settings → Last.fm → API account.

Then click **Connect**, approve Lychee in the browser page that opens, and you're done. No password is stored.

By default Lychee scrobbles a song's main artist: "Daft Punk feat. Pharrell Williams", or a file tagged with
both artists, counts for Daft Punk, which matches how Last.fm files these songs. The title is sent as tagged.
Settings → Last.fm → **Artist to scrobble** → *Exact tags* sends the artist tag as written instead.

## Keyboard shortcuts

| Action | Keys |
|---|---|
| Play / pause | `Space` |
| Previous / next track | `Ctrl ←` / `Ctrl →` |
| Seek −10 s / +10 s | `←` / `→` |
| Volume down / up | `Ctrl ↓` / `Ctrl ↑` |
| Search and commands | `Ctrl K` (or `Ctrl F`) |
| Mini player | `Ctrl M` |
| Toggle the side panel | `Ctrl Q` |
| Settings | `Ctrl ,` |
| Back / close | `Esc` |
| Tag editor: save / undo / redo | `Ctrl S` / `Ctrl Z` / `Ctrl Shift Z` |
| Tag editor: select all files | `Ctrl A` |

On a Mac, press `⌘` instead of `Ctrl`. The side panel is `⌃⌘S` there, because `⌘Q` quits.

## Where Lychee keeps things

| | Linux | Windows | macOS |
|---|---|---|---|
| Settings | `~/.config/lychee/config.toml` | `%APPDATA%\Lychee\config\config.toml` | `~/Library/Application Support/Lychee/config.toml` |
| Library database, scrobble queue | `~/.local/share/lychee/` | `%APPDATA%\Lychee\data\` | `~/Library/Application Support/Lychee/` |
| Artwork cache | `~/.cache/lychee/` | `%LOCALAPPDATA%\Lychee\cache\` | `~/Library/Caches/Lychee/` |

On Android everything lives in Lychee's own app storage, which Android removes when you uninstall it.
Set `LYCHEE_HOME=/some/folder` to keep everything in one place (portable installs, testing).
Lychee only changes your music files when you save in the tag editor.

## Project layout

```
crates/
  lychee-core      domain model, play queue (shuffle, repeat, play next), formatting helpers
  lychee-audio     playback engine: Symphonia + pure-Rust Opus, rubato resampling, gapless playback,
                   cpal output, per-track gain, an EBU R128 loudness meter, equalizer, crossfeed and mono
  lychee-library   scanning, tags (lofty), artwork + colors, SQLite store, fuzzy search, lyrics
  lychee-lastfm    Last.fm auth, now playing, scrobbling with an offline queue
  lychee-platform  MPRIS (Linux), System Media Transport Controls (Windows), Now Playing (macOS),
                   Android's media session and Activity (through Java), the tray icon, one running instance
  lychee-tagger    tag editor engine: lossless tag writing, EasyTAG masks, text clean-up, artist credits, undo
  lychee-lookup    MusicBrainz, Cover Art Archive and LRCLIB clients, album detection and matching
  lychee           the app: Slint UI (ui/, and ui/phone/ for Android), controller, settings, mini player,
                   tray drop-down
packaging/         Linux installer and packages, Windows installer and icon, macOS app and disk image,
                   the Android APK (manifest, Java, resources), release notes
design/            interactive design prototypes (the app implements direction D, "Flow")
docs/              features, architecture and technology notes
```

The design is documented in [`docs/architecture.md`](docs/architecture.md). Every UI callback becomes an
action handled by one controller, and each subsystem sits behind its own crate so it can be extended or
replaced.

**Developer tips:** `LYCHEE_SCREENSHOT=out.png LYCHEE_SCREENSHOT_SCENE="page:songs" cargo run` renders the
UI headlessly to a PNG (see `crates/lychee/src/screenshot.rs`); with `LYCHEE_PHONE_UI=1` it builds and renders
the Android interface instead.
`cargo run -p lychee-tagger --example tag -- FILE title=Hi` prints or edits a file's tags, and
`cargo run -p lychee-lookup --example lookup -- "Artist" "Album"` tries a live lookup.

## License

Lychee is licensed under the [Apache License 2.0](LICENSE).

- The UI is built with [Slint](https://slint.dev), used under the Slint Royalty-free License 2.0. Its
  attribution appears in Settings → About.

  [![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png)](https://slint.dev)
- Bundled fonts: [Geist and Geist Mono](https://github.com/vercel/geist-font), SIL Open Font License 1.1 (`crates/lychee/ui/fonts/OFL.txt`).
- Icons are Feather-style outlines drawn for Lychee. The Android notification's buttons are
  [Material Design icons](https://fonts.google.com/icons) (Apache 2.0).
- Notable dependencies: Symphonia (MPL-2.0), cpal, rubato, lofty, rusqlite, opus-decoder, mpris-server (MPL-2.0), nucleo-matcher (MPL-2.0).
  On Android the UI is drawn with [Skia](https://skia.org) (BSD-3-Clause).
- Online data comes from [MusicBrainz](https://musicbrainz.org) (CC0), the
  [Cover Art Archive](https://coverartarchive.org) and [LRCLIB](https://lrclib.net). Lookups only run when you ask
  for them, and Lychee respects MusicBrainz's limit of one request per second.
