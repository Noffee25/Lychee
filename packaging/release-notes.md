**Lychee 0.1.3** puts Lychee in your top bar, menu bar or notification area, with a small player that drops
down from its icon, and can keep playing with the window closed.

## Download

| Your system | File | How to install |
|---|---|---|
| **Fedora** (also openSUSE, RHEL) | `lychee-0.1.3-1.x86_64.rpm` | Double-click it to install with GNOME Software, or run `sudo dnf install ./lychee-0.1.3-1.x86_64.rpm` (`sudo zypper install ./…` on openSUSE). It updates an installed older version, and dnf installs the libraries it needs. |
| **Windows 10 / 11** (64-bit) | `Lychee-0.1.3-windows-x64-setup.exe` | Run it. It installs for your account (no admin needed) or, if you choose, for everyone, and updates an installed older version. |
| Windows, without installing | `Lychee-0.1.3-windows-x64-portable.zip` | Unzip anywhere and run `lychee.exe`. |
| **macOS 11 or newer** (Apple silicon and Intel) | `Lychee-0.1.3-macos.dmg` | Open it and drag Lychee into Applications. The first time you open it, see *Opening Lychee on a Mac* below. |
| **Ubuntu, Debian, Mint, Pop!_OS** | `lychee_0.1.3_amd64.deb` | `sudo apt install ./lychee_0.1.3_amd64.deb` (apt installs the libraries it needs) |
| **Any other Linux** (Arch, Manjaro…) | `lychee-0.1.3-linux-x86_64.tar.xz` | Unpack it, open a terminal in the folder and run `./install.sh`. It installs any missing libraries with your package manager, then Lychee for your account (`--system` for everyone, `--uninstall` to remove it). |
| **Android 8 or newer** (phones and tablets) | `Lychee-0.1.3-android.apk` | Download it on your phone and open it. The first time, Android asks you to allow installing apps from your browser (or file manager). Later versions install over it. |

`SHA256SUMS.txt` has checksums for every file.

## What's new

- **Lychee for Android:** the same player on your phone, made for a touch screen. Albums, artists, songs and
  your library sit in tabs; Now Playing fills the screen, with the lyrics and the queue a tap away; a long
  press on a song or album brings up its actions. The playback notification has the cover and the controls,
  and works on the lock screen, in Quick Settings, and with headset and Bluetooth buttons.
- **Tray icon:** Lychee's icon sits in the top bar on Linux, the menu bar on a Mac and the notification area
  on Windows. Click it and a small player drops down with the cover, the song, a seek bar and the playback
  buttons, plus buttons that bring back the full window or quit Lychee.
- **Close to the tray:** turn it on in Settings → Tray icon, and closing the window keeps the music playing.
  Quit from the drop-down or with "Quit Lychee" in the command palette (Ctrl+K; ⌘Q on a Mac). The same card
  can hide the icon.

## Good to know

- **Windows SmartScreen:** Windows may warn that it "protected your PC", because the installer isn't code-signed yet. Choose *More info → Run anyway*.
- **Linux requirements:** glibc 2.35 or newer (Ubuntu 22.04+, Debian 12+, Fedora 36+, current Arch, openSUSE Tumbleweed).
- **Wayland:** the mini player runs through XWayland so it can stay above other windows. You can turn that off in Settings → Appearance.
- **Tray icon on GNOME:** GNOME shows tray icons only with the
  [AppIndicator extension](https://extensions.gnome.org/extension/615/appindicator-support/) (Ubuntu ships it).
  Without it, closing the window quits Lychee as before.
- **Android:** Lychee plays the music stored on your phone or SD card, and asks for access to music on the
  first start. Cover images and `.lrc` lyrics files next to your songs also need "All files access": turn on
  *Cover images and lyrics files* in Settings → Library. The app is for 64-bit ARM phones, which is nearly
  every phone sold since 2017.
- **Last.fm:** scrobbling needs a free Last.fm API account. Enter its key in Settings → Last.fm.
- **Opening Lychee on a Mac:** Lychee isn't notarised by Apple, so the first time you open it macOS says
  it can't check it for malware. Click **Done**, open **System Settings → Privacy & Security**, and click
  **Open Anyway** next to the message about Lychee. You only need to do this once. Or, in Terminal:
  `xattr -dr com.apple.quarantine /Applications/Lychee.app`.
- **The macOS version and the Windows and Mac tray icons** are still new: please report anything odd.
