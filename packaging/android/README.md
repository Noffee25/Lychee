# Lychee for Android

The Android app is the same Rust program as the desktop one, with the phone interface
(`crates/lychee/ui/phone/`) and a little Java for what only Java can do. There's no Gradle project:
`build-apk.sh` drives the SDK's tools directly.

| File | What it is |
|---|---|
| `AndroidManifest.xml` | The app: permissions, the Activity, the playback service |
| `java/…/MainActivity.java` | A `NativeActivity` that loads `liblychee.so`; permissions, the folder picker, the system bars, Back |
| `java/…/Bridge.java` | What Rust calls (`crates/lychee-platform/src/android.rs`) and the native methods it registers |
| `java/…/Media.java` | The media session, the playback notification, audio focus, "headphones unplugged", the wake lock |
| `java/…/PlaybackService.java` | The foreground service that keeps Lychee playing in the background |
| `java/…/MediaButtons.java` | The notification's buttons (Android 12 and earlier) |
| `res/` | Icons (vector drawables), strings, the theme |
| `make-icons.py` | Writes the launcher and notification icons from the logo's geometry |
| `build-apk.sh` | Builds and signs the APK |

## Building

You need the Android SDK with a platform (android-35), build-tools and an NDK (r27 or later), a JDK 17,
and the Rust target:

```bash
rustup target add aarch64-linux-android
```

```bash
ANDROID_HOME=~/Library/Android/sdk packaging/android/build-apk.sh
```

That writes `target/android/Lychee-VERSION-android.apk`, signed with a throwaway debug key unless
`ANDROID_KEYSTORE` is set (see the script's header). `ABIS="arm64-v8a x86_64"` adds more ABIs. Install it
with `adb install -r target/android/Lychee-*-android.apk` and read its log with `adb logcat -s lychee`.

The phone interface can be tried without Android: build with `LYCHEE_PHONE_UI=1` (see CLAUDE.md for
screenshots).

### Trying it in an emulator

```bash
sdkmanager "emulator" "system-images;android-35;google_apis;arm64-v8a"
```

```bash
avdmanager create avd -n lychee-test -k "system-images;android-35;google_apis;arm64-v8a" -d pixel_8
```

```bash
emulator -avd lychee-test -no-window -no-boot-anim
```

Its sound comes out of the computer, so turn the media volume down first
(`adb shell cmd audio set-volume 3 0`). Copy some music over with `adb push ~/Music/Album /sdcard/Music/`,
then install the APK. `adb shell input tap X Y`, `adb exec-out screencap -p > shot.png` and
`adb shell dumpsys media_session` (or `notification`) show what the app and its notification are doing;
`adb emu gsm call 5551234` rings it.

## The release key

Android installs an update only if it's signed with the same key as the installed app, so every release
must be signed with one key, kept forever. The release workflow reads it from four repository secrets
(Settings → Secrets and variables → Actions):

| Secret | Value |
|---|---|
| `ANDROID_KEYSTORE_BASE64` | The keystore file, base64-encoded (`base64 -i lychee-release.jks`) |
| `ANDROID_KEYSTORE_PASSWORD` | The keystore's password |
| `ANDROID_KEY_ALIAS` | The key's alias (e.g. `lychee`) |
| `ANDROID_KEY_PASSWORD` | The key's password (often the same) |

Make the keystore once, and keep a copy somewhere safe (losing it means people have to uninstall Lychee
to install the next version):

```bash
keytool -genkeypair -keystore lychee-release.jks -alias lychee -keyalg RSA -keysize 4096 -validity 36500 -dname "CN=Lychee"
```

Without the secrets the Android job fails, and with it the release, rather than publish an APK that
could never be updated.
