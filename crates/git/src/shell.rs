//! Shells used for commands supplied by the user.
use std::path::PathBuf;

#[cfg(unix)]
pub(crate) fn sh() -> crate::Result<PathBuf> {
    Ok("/bin/sh".into())
}

#[cfg(windows)]
pub(crate) fn sh() -> crate::Result<PathBuf> {
    // Git for Windows normally puts only Git/cmd on PATH. Avoid resolving
    // a bare sh.exe relative to the repository that the command will run in.
    let path = std::env::var_os("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&path).filter(|dir| dir.is_absolute()) {
        if !dir.join("git.exe").is_file() {
            continue;
        }
        for root in dir.ancestors().skip(1).take(2) {
            let shell = root.join("bin/sh.exe");
            if shell.is_file() {
                return Ok(shell);
            }
        }
    }
    Err(crate::GitError::NotFound("Cannot find sh.exe alongside Git for Windows".into()))
}

pub(crate) fn login() -> crate::Result<PathBuf> {
    #[cfg(unix)]
    if let Some(shell) = std::env::var_os("SHELL").filter(|s| !s.is_empty()) {
        return Ok(shell.into());
    }
    #[cfg(target_os = "macos")]
    return Ok("/bin/zsh".into());
    #[cfg(not(target_os = "macos"))]
    sh()
}
