//! The Trash, or the Recycle Bin on Windows.

use std::{io, path::Path, path::PathBuf};

/// Moves a file or folder to the Trash, as the Finder does, and says where it is now. It never deletes: on a
/// disk without a Trash it fails.
#[cfg(target_os = "macos")]
pub fn move_to_trash(path: &Path) -> io::Result<PathBuf> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let text = path.to_str().ok_or_else(|| io::Error::other("the name isn't plain text"))?;
    if !path.is_absolute() {
        return Err(io::Error::other("not a full path"));
    }
    let url = NSURL::fileURLWithPath(&NSString::from_str(text));
    let mut now = None;
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, Some(&mut now))
        .map_err(|e| io::Error::other(e.localizedDescription().to_string()))?;
    let now = now.and_then(|url| url.path()).map(|path| PathBuf::from(path.to_string()));
    Ok(now.unwrap_or_else(|| path.to_path_buf()))
}

/// Asks Windows, and says where it was: Windows doesn't tell where in the Recycle Bin it is.
#[cfg(windows)]
pub fn move_to_trash(path: &Path) -> io::Result<PathBuf> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW,
        SHFileOperationW,
    };
    if !path.is_absolute() {
        return Err(io::Error::other("not a full path"));
    }
    // It takes a list of names that ends with an empty one.
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::Error::other("the name has a NUL character"));
    }
    let mut names = wide;
    names.extend([0, 0]);
    // SAFETY: a struct of numbers and pointers, for which zeros mean "not given".
    let mut ask: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    ask.wFunc = FO_DELETE;
    ask.pFrom = names.as_ptr();
    // Windows asks before it deletes for good, which it does on disks without a Recycle Bin.
    let flags = FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOF_WANTNUKEWARNING;
    ask.fFlags = flags as u16;
    // SAFETY: the names live until the call is over.
    let code = unsafe { SHFileOperationW(&mut ask) };
    match (code, ask.fAnyOperationsAborted) {
        (0, 0) => Ok(path.to_path_buf()),
        (0, _) => Err(io::Error::other("Windows stopped it")),
        (code, _) => Err(io::Error::other(format!("Windows can't move it to the Recycle Bin ({code})"))),
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn move_to_trash(path: &Path) -> io::Result<PathBuf> {
    let home = std::env::home_dir().unwrap_or_default();
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
    free_desktop(path, &data.unwrap_or_else(|| home.join(".local/share")).join("Trash"), now)
}

/// The trash that the desktops on Linux share: the file goes to `files`, and a note about where it was to `info`.
/// <https://specifications.freedesktop.org/trash-spec/latest/>
#[cfg(all(unix, any(test, not(target_os = "macos"))))]
fn free_desktop(path: &Path, trash: &Path, now: i64) -> io::Result<PathBuf> {
    use std::{fs, io::Write, os::unix::ffi::OsStrExt, os::unix::fs::DirBuilderExt};

    let name = path.file_name().filter(|_| path.is_absolute()).ok_or_else(|| io::Error::other("not a full path"))?;
    // Before writing the note, or a file that is gone would leave one.
    path.symlink_metadata()?;
    let (files, notes) = (trash.join("files"), trash.join("info"));
    for folder in [&files, &notes] {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    }
    let place: String = path.as_os_str().as_bytes().iter().fold(String::new(), |mut all, &byte| {
        match byte {
            b'/' | b'-' | b'_' | b'.' | b'~' => all.push(byte as char),
            byte if byte.is_ascii_alphanumeric() => all.push(byte as char),
            byte => all += &format!("%{byte:02X}"),
        }
        all
    });
    let local = now + crate::time::local_offset_at(now);
    let clock = local.rem_euclid(86_400);
    let when = format!("{}T{:02}:{:02}:{:02}", crate::time::iso_day(local), clock / 3600, clock / 60 % 60, clock % 60);
    let note = format!("[Trash Info]\nPath={place}\nDeletionDate={when}\n");
    for n in 1..1000 {
        let mut name = name.to_os_string();
        if n > 1 {
            name.push(format!(".{n}"));
        }
        let mut info = name.clone();
        info.push(".trashinfo");
        // Whoever makes the note has the name.
        let info = notes.join(info);
        let mut file = match fs::File::create_new(&info) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            file => file?,
        };
        let now = files.join(name);
        let moved = file.write_all(note.as_bytes()).and_then(|()| match now.symlink_metadata() {
            Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
            Err(_) => fs::rename(path, &now),
        });
        match moved {
            Ok(()) => return Ok(now),
            Err(e) => {
                let _ = fs::remove_file(&info);
                match e.kind() {
                    io::ErrorKind::AlreadyExists => {}
                    io::ErrorKind::CrossesDevices => {
                        return Err(io::Error::other("it is on another disk than the trash"));
                    }
                    _ => return Err(e),
                }
            }
        }
    }
    Err(io::Error::other("the trash is full of files with this name"))
}

#[cfg(all(test, unix))]
mod free_desktop_tests {
    use super::*;

    #[test]
    fn files_of_the_same_name_keep_their_places() {
        let home = tempfile::tempdir().unwrap();
        let (file, trash) = (home.path().join("a b%.txt"), home.path().join("Trash"));
        for (text, name) in [("one", "a b%.txt"), ("two", "a b%.txt.2")] {
            std::fs::write(&file, text).unwrap();
            assert_eq!(free_desktop(&file, &trash, 1_766_750_400).unwrap(), trash.join("files").join(name));
            assert_eq!(std::fs::read_to_string(trash.join("files").join(name)).unwrap(), text);
            let note = std::fs::read_to_string(trash.join("info").join(format!("{name}.trashinfo"))).unwrap();
            assert!(
                note.starts_with("[Trash Info]\nPath=/") && note.contains("/a%20b%25.txt\nDeletionDate=20"),
                "{note}"
            );
        }
        assert!(free_desktop(&file, &trash, 0).is_err(), "it is gone");
        assert!(free_desktop(Path::new("a"), &trash, 0).is_err());
        assert_eq!(std::fs::read_dir(trash.join("info")).unwrap().count(), 2, "no note about what failed");
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    /// Leaves an empty file in the real Trash, so it only runs when asked for.
    #[test]
    #[ignore = "puts a file in the Trash"]
    fn a_file_goes_to_the_trash() {
        let path = std::env::temp_dir().join(format!("oxel-trash-test-{}.txt", std::process::id()));
        std::fs::write(&path, "").unwrap();
        let now = move_to_trash(&path).unwrap();
        assert!(!path.exists() && now != path && now.to_string_lossy().contains("Trash"), "{}", now.display());
        assert!(move_to_trash(&path).is_err(), "it is gone");
    }
}
