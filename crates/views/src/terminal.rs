//! Opens the user's terminal with a command in it, for what Oxel can't do itself.

use std::{ffi::OsStr, io, path::Path};

/// `text` as one word of a shell.
#[cfg(unix)]
fn quoted(text: &OsStr) -> io::Result<String> {
    let text = text.to_str().ok_or_else(|| io::Error::other("its name has characters that a terminal can't take"))?;
    Ok(format!("'{}'", text.replace('\'', r"'\''")))
}

/// Goes to a folder and runs a command there. The file removes itself first, so nothing stays behind.
#[cfg(unix)]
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
    Err(io::Error::other(ui::mac!("macOS found no terminal to open")))
}

/// Runs a command in the first terminal that is there. The user's choice in `$TERMINAL` comes first.
#[cfg(not(any(target_os = "macos", windows)))]
pub fn run(folder: &Path, command: &[&OsStr]) -> io::Result<()> {
    use std::{fs::OpenOptions, io::Write, os::unix::fs::OpenOptionsExt, process::Command, time::SystemTime};

    let text = script(folder, command)?;
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_nanos();
    // The folder of this session belongs to the user alone. In `/tmp` the rights of the file have to do.
    let place = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, Into::into);
    let file = place.join(format!("oxel-{now}.sh"));
    OpenOptions::new().write(true).create_new(true).mode(0o600).open(&file)?.write_all(text.as_bytes())?;
    let chosen = std::env::var("TERMINAL").unwrap_or_default();
    let known: [(&str, &[&str]); 9] = [
        (&chosen, &["-e"]),
        ("xdg-terminal-exec", &[]),
        ("ptyxis", &["--"]),
        ("gnome-terminal", &["--"]),
        ("konsole", &["-e"]),
        ("kitty", &[]),
        ("alacritty", &["-e"]),
        ("foot", &[]),
        ("xterm", &["-e"]),
    ];
    for (program, before) in known.into_iter().filter(|(program, _)| !program.is_empty()) {
        if let Ok(mut child) = Command::new(program).args(before).arg("/bin/sh").arg(&file).spawn() {
            std::thread::spawn(move || child.wait());
            return Ok(());
        }
    }
    let _ = std::fs::remove_file(&file);
    Err(io::Error::other("no terminal was found. Name yours in the variable TERMINAL"))
}

/// Windows gives a program a window of its own, so no shell has to read the command.
#[cfg(windows)]
pub fn run(folder: &Path, command: &[&OsStr]) -> io::Result<()> {
    use std::{os::windows::process::CommandExt, process::Command};

    const CREATE_NEW_CONSOLE: u32 = 0x10;
    let (program, args) = command.split_first().ok_or_else(|| io::Error::other("there is nothing to run"))?;
    Command::new(program).args(args).current_dir(folder).creation_flags(CREATE_NEW_CONSOLE).spawn().map(drop)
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
