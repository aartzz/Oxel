//! Only fixed words and counts can reach the log.

use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

const CURRENT: &str = "oxel.log";
const OLD: &str = "oxel.old.log";
const LIMIT: usize = 512 * 1024;
const COPY: usize = 64 * 1024;
static FOLDER: OnceLock<Mutex<PathBuf>> = OnceLock::new();

pub fn install(folder: &Path) {
    FOLDER.get_or_init(|| {
        let _ = fs::create_dir_all(folder);
        Mutex::new(folder.to_owned())
    });
}

pub fn line(what: &'static str, numbers: &[(&'static str, i64)]) {
    let Some(folder) = FOLDER.get() else { return };
    let folder = folder.lock().unwrap_or_else(|e| e.into_inner());
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let mut entry = format!("{} {what}", crate::date(now.into()));
    for (name, value) in numbers {
        entry.push_str(&format!(" {name}={value}"));
    }
    entry.push('\n');
    if entry.len() > LIMIT {
        return;
    }
    let path = folder.join(CURRENT);
    if bytes(&path) > (LIMIT - entry.len()) as u64 && fs::rename(&path, folder.join(OLD)).is_err() {
        return;
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = file.write_all(entry.as_bytes());
    }
}

fn bytes(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |m| m.len())
}

pub fn size(folder: &Path) -> u64 {
    bytes(&folder.join(OLD)).saturating_add(bytes(&folder.join(CURRENT)))
}

pub fn text(folder: &Path) -> String {
    let mut all = fs::read(folder.join(OLD)).unwrap_or_default();
    all.extend(fs::read(folder.join(CURRENT)).unwrap_or_default());
    let start = if all.len() > COPY {
        let before = all.len() - COPY - 1;
        all[before..].iter().position(|b| *b == b'\n').map_or(all.len(), |i| before + i + 1)
    } else {
        0
    };
    String::from_utf8_lossy(&all[start..]).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_rotate_and_copy_only_whole_lines() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        line("Before", &[]);
        install(folder);
        line("The sync failed", &[("status", 502), ("waited", 12)]);
        let entry = text(folder);
        assert_eq!(&entry[19..], " The sync failed status=502 waited=12\n");
        assert_eq!(entry[..19].replace(|c: char| c.is_ascii_digit(), "0"), "0000-00-00 00:00:00");
        fs::write(folder.join(OLD), "discard\n").unwrap();
        let last = "last\n";
        fs::write(folder.join(CURRENT), format!("{}\n{last}", "x".repeat(LIMIT - last.len() - 1))).unwrap();
        line("Next", &[]);
        let next = fs::read_to_string(folder.join(CURRENT)).unwrap();
        assert!(next.ends_with(" Next\n"));
        assert_eq!(size(folder), (LIMIT + next.len()) as u64);
        assert_eq!(text(folder), format!("{last}{next}"));
        fs::write(folder.join(CURRENT), "a\n".repeat(COPY / 2)).unwrap();
        assert_eq!(text(folder).len(), COPY);
    }
}
