fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    let root = ui_root();
    // `cfg(phone_ui)`: the Rust side of what only the phone interface has.
    println!("cargo::rustc-check-cfg=cfg(phone_ui)");
    if root.contains("phone") {
        println!("cargo::rustc-cfg=phone_ui");
    }
    slint_build::compile_with_config(root, config).expect("failed to compile the Slint UI");
    windows_icon();
}

/// The desktop window, or the phone interface: on Android, or anywhere with LYCHEE_PHONE_UI=1 (so
/// the headless screenshots can show it, see CLAUDE.md).
fn ui_root() -> &'static str {
    println!("cargo:rerun-if-env-changed=LYCHEE_PHONE_UI");
    let android = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "android");
    let forced = std::env::var("LYCHEE_PHONE_UI").is_ok_and(|v| !v.is_empty() && v != "0");
    if android || forced { "ui/phone/phone.slint" } else { "ui/app.slint" }
}

/// Give lychee.exe its icon. `assets/windows/lychee.res` is a compiled resource file (made by
/// `packaging/windows/make-icon.py`); MSVC's linker takes it as an input, so no resource
/// compiler is needed. Set LYCHEE_NO_EXE_ICON=1 to leave it out.
fn windows_icon() {
    println!("cargo:rerun-if-env-changed=LYCHEE_NO_EXE_ICON");
    let windows = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows");
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc");
    if !windows || !msvc || std::env::var_os("LYCHEE_NO_EXE_ICON").is_some() {
        return;
    }
    let manifest = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let res = manifest.join("../../assets/windows/lychee.res");
    println!("cargo:rerun-if-changed={}", res.display());
    if res.exists() {
        println!("cargo:rustc-link-arg-bins={}", res.display());
    }
}
