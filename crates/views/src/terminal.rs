//! Opens the user's terminal with a command in it, for what Oxel can't do itself.

use std::{ffi::OsStr, io, path::Path};

/// `text` as one word of a shell.
fn quoted(text: &OsStr) -> io::Result<String> {
    let text = text.to_str().ok_or_else(|| io::Error::other("its name has characters that a terminal can't take"))?;
    Ok(format!("'{}'", text.replace('\'', r"'\''")))
}

/// Goes to a folder and runs a command there. The file removes itself first, so nothing stays behind.
fn script(folder: &Path, command: &[&OsStr]) -> io::Result<String> {
    let words: Vec<String> = command.iter().map(|word| quoted(word)).collect::<io::Result<_>>()?;
    let folder = quoted(folder.as_os_str())?;
    Ok(format!("#!/bin/sh\nrm -f -- \"$0\"\ncd -- {folder} && exec {}\n", words.join(" ")))
}

/// Runs a command in a new window of the terminal that the user chose for `.command` files.
#[cfg(target_os = "macos")]
pub fn run(folder: &Path, command: &[&OsStr]) -> io::Result<()> {
    use std::{fs::OpenOptions, io::Write, os::unix::fs::OpenOptionsExt, process::Command, time::SystemTime};

    let text = script(folder, command)?;
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_nanos();
    // On a Mac this folder belongs to the user alone.
    let file = std::env::temp_dir().join(format!("oxel-{now}.command"));
    OpenOptions::new().write(true).create_new(true).mode(0o700).open(&file)?.write_all(text.as_bytes())?;
    if Command::new("/usr/bin/open").arg(&file).status()?.success() {
        return Ok(());
    }
    let _ = std::fs::remove_file(&file);
    Err(io::Error::other("macOS found no terminal to open"))
}

#[cfg(not(target_os = "macos"))]
pub fn run(folder: &Path, command: &[&OsStr]) -> io::Result<()> {
    script(folder, command)?;
    Err(io::Error::other("Oxel can only open a terminal on a Mac so far"))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_only_a_folder() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join("it's; touch \"$(echo bad)\" `echo worse`");
        std::fs::create_dir(&folder).unwrap();
        let file = home.path().join("go.command");
        let words = ["/bin/sh", "-c", "pwd; echo \"$1\"", "sh", "a 'b' $HOME"].map(OsStr::new);
        std::fs::write(&file, script(&folder, &words).unwrap()).unwrap();
        let said = std::process::Command::new("/bin/sh").arg(&file).output().unwrap();
        let said = String::from_utf8(said.stdout).unwrap();
        assert_eq!(said, format!("{}\na 'b' $HOME\n", folder.display()));
        assert!(!file.exists(), "the file stays behind");
        assert_eq!(std::fs::read_dir(home.path()).unwrap().count(), 1);
    }
}
