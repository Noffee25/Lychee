//! Lychee: a modern music player for Linux, Windows and macOS (and Android, see `lib.rs`).

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(not(target_os = "android"))]
fn main() -> anyhow::Result<()> {
    lychee::run()
}

/// On Android Lychee is the library an Activity loads (`android.rs`), not a program.
#[cfg(target_os = "android")]
fn main() {}
