//! The Trash of this Mac.

use std::{io, path::Path, path::PathBuf};

/// Moves a file or folder to the Trash, as the Finder does, and says where it is now. It never deletes: on a
/// disk without a Trash it fails.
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

#[cfg(test)]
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
