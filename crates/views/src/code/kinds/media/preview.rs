//! An optional still for cached videos. Only the selected file descriptor goes
//! to the decoder. It cannot follow a playlist or fetch remote media.
use std::{
    fs::File,
    io::{Read, Seek},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

use super::super::picture;
use gpui_kit::Image;

fn decoder() -> Option<PathBuf> {
    let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|p| p.is_absolute())
        .map(|p| p.join(name))
        .find(|p| p.is_file())
}

pub(super) fn still(file: &Path) -> Result<Arc<Image>, &'static str> {
    let mut command = Command::new(decoder().ok_or("Install FFmpeg 6.1 or later to preview a video.")?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let unavailable = "The video preview is unavailable.";
    let input = File::open(file).map_err(|_| "The file is no longer in the cache.")?;
    let mut output = tempfile::tempfile().map_err(|_| unavailable)?;
    let mut child = command
        .args(["-nostdin", "-v", "error", "-protocol_whitelist", "fd", "-f", "mov", "-threads", "1", "-i", "fd:"])
        .args(["-an", "-sn", "-dn", "-frames:v", "1", "-vf", "scale=960:540:force_original_aspect_ratio=decrease"])
        .args(["-threads", "1", "-f", "image2pipe", "-vcodec", "png", "pipe:1"])
        .stdin(input)
        .stdout(output.try_clone().map_err(|_| unavailable)?)
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| unavailable)?;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return Err(unavailable),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(40)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(unavailable);
            }
        }
    }
    output.rewind().map_err(|_| unavailable)?;
    let mut png = vec![];
    output.take(4 << 20).read_to_end(&mut png).map_err(|_| unavailable)?;
    picture::decode(&png).and_then(picture::encode).ok_or(unavailable)
}

#[test]
fn reads_a_silent_first_frame_and_rejects_bad_input() {
    let Some(program) = decoder() else { return };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("one frame.mp4");
    let made = Command::new(program)
        .args(["-v", "error", "-f", "lavfi", "-i", "color=blue:s=32x32", "-frames:v", "1", "-c:v", "mpeg4"])
        .arg(&path)
        .status()
        .unwrap();
    assert!(made.success());
    assert!(still(&path).is_ok());
    std::fs::write(&path, b"invalid").unwrap();
    assert!(still(&path).is_err());
}
