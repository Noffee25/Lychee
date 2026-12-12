//! The desktop's file dialogs (rfd). Call them from a worker thread: they block until the user is
//! done.
//!
//! Android has none of these. Adding a music folder goes through the system's folder picker there
//! (`lychee_platform::android::pick_folder`), and the tag editor isn't part of the phone interface,
//! so these simply return nothing.

use std::path::PathBuf;

pub fn pick_folder(title: &str) -> Option<PathBuf> {
    #[cfg(not(target_os = "android"))]
    return rfd::FileDialog::new().set_title(title).pick_folder();
    #[cfg(target_os = "android")]
    {
        let _ = title;
        None
    }
}

pub fn pick_files(title: &str, filter: &str, extensions: &[&str]) -> Option<Vec<PathBuf>> {
    #[cfg(not(target_os = "android"))]
    return rfd::FileDialog::new().set_title(title).add_filter(filter, extensions).pick_files();
    #[cfg(target_os = "android")]
    {
        let _ = (title, filter, extensions);
        None
    }
}

pub fn pick_file(title: &str, filter: &str, extensions: &[&str]) -> Option<PathBuf> {
    #[cfg(not(target_os = "android"))]
    return rfd::FileDialog::new().set_title(title).add_filter(filter, extensions).pick_file();
    #[cfg(target_os = "android")]
    {
        let _ = (title, filter, extensions);
        None
    }
}

pub fn save_file(title: &str, file_name: &str, directory: Option<PathBuf>) -> Option<PathBuf> {
    #[cfg(not(target_os = "android"))]
    {
        let mut dialog = rfd::FileDialog::new().set_title(title).set_file_name(file_name);
        if let Some(dir) = directory {
            dialog = dialog.set_directory(dir);
        }
        dialog.save_file()
    }
    #[cfg(target_os = "android")]
    {
        let _ = (title, file_name, directory);
        None
    }
}
