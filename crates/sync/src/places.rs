//! Folders that each system keeps somewhere else.

use std::path::PathBuf;

/// Where the user's downloads go.
pub fn downloads() -> PathBuf {
    let home = std::env::home_dir().unwrap_or_default();
    chosen(&home).unwrap_or_else(|| home.join("Downloads"))
}

#[cfg(target_os = "macos")]
fn chosen(_: &std::path::Path) -> Option<PathBuf> {
    None
}

/// The folder may be on another disk.
#[cfg(windows)]
fn chosen(_: &std::path::Path) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath},
    };
    let mut path = std::ptr::null_mut::<u16>();
    // SAFETY: Windows writes a text that ends with a zero, or nothing. It has to be freed either way, once.
    unsafe {
        let code = SHGetKnownFolderPath(&FOLDERID_Downloads, 0, std::ptr::null_mut(), &mut path);
        let found = (code == 0 && !path.is_null()).then(|| {
            let len = (0..).take_while(|i| *path.add(*i) != 0).count();
            PathBuf::from(std::ffi::OsString::from_wide(std::slice::from_raw_parts(path, len)))
        });
        CoTaskMemFree(path.cast());
        found
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
fn chosen(home: &std::path::Path) -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
    in_user_dirs(&std::fs::read_to_string(config.join("user-dirs.dirs")).ok()?, home)
}

/// The desktops on Linux write the translated names of these folders in a file: `XDG_DOWNLOAD_DIR="$HOME/Hämtningar"`.
#[cfg(any(all(test, unix), not(any(target_os = "macos", windows))))]
fn in_user_dirs(text: &str, home: &std::path::Path) -> Option<PathBuf> {
    let line = text.lines().rev().find_map(|line| line.trim().strip_prefix("XDG_DOWNLOAD_DIR="))?;
    let path = line.trim().trim_matches('"');
    let path = match path.strip_prefix("$HOME") {
        Some(rest) => home.join(rest.trim_matches('/')),
        None => PathBuf::from(path),
    };
    // The home folder itself stands for "none".
    (path.is_absolute() && path != home.join("")).then_some(path)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_translated_folder_is_found() {
        let read = |text: &str| in_user_dirs(text, std::path::Path::new("/home/ana"));
        assert_eq!(
            read("# x\nXDG_DOWNLOAD_DIR=\"$HOME/Hämtningar\"\n").unwrap(),
            PathBuf::from("/home/ana/Hämtningar")
        );
        assert_eq!(read("XDG_DOWNLOAD_DIR=\"/data/new\"").unwrap(), PathBuf::from("/data/new"));
        assert!(read("XDG_DOWNLOAD_DIR=\"$HOME/\"").is_none());
        assert!(read("XDG_MUSIC_DIR=\"$HOME/Music\"").is_none());
    }
}
