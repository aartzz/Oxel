//! The list of files in a zip or tar, from its directory. Nothing is unpacked.

/// Files that are listed. More of them are only counted.
pub const MAX_ENTRIES: usize = 20_000;
/// Letters of a name that are kept.
const MAX_NAME: usize = 1_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub size: u64,
    pub folder: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Archive {
    pub entries: Vec<Entry>,
    /// Entries that aren't listed.
    pub more: usize,
    /// The list stops where the file breaks off.
    pub cut: bool,
}

impl Archive {
    fn push(&mut self, name: &str, size: u64, folder: bool) {
        if self.entries.len() == MAX_ENTRIES {
            self.more += 1;
            return;
        }
        let name = name.chars().filter(|c| !c.is_control()).take(MAX_NAME).collect();
        self.entries.push(Entry { name, size, folder });
    }
}

pub fn is_archive(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    [".zip", ".jar", ".whl", ".vsix", ".nupkg", ".tar"].iter().any(|end| path.ends_with(end))
}

/// What a zip or tar holds. The error says what is wrong with the file.
pub fn list(bytes: &[u8]) -> Result<Archive, &'static str> {
    if bytes.get(257..262) == Some(b"ustar") {
        return Ok(tar(bytes));
    }
    zip(bytes)
}

fn number(bytes: &[u8], at: usize, len: usize) -> Option<u64> {
    let part = bytes.get(at..at.checked_add(len)?)?;
    Some(part.iter().rev().fold(0, |n, b| n << 8 | u64::from(*b)))
}

fn zip(bytes: &[u8]) -> Result<Archive, &'static str> {
    const BROKEN: &str = "This archive is damaged: its list of files is missing.";
    const END: usize = 22;
    // The directory's place stands at the very end, before a comment of up to 64 KB.
    let last = bytes.len().checked_sub(END).ok_or(BROKEN)?;
    let mut places = (last.saturating_sub(0xffff)..=last).rev();
    // A ZIP comment is arbitrary bytes and may itself contain the end signature.
    let end = places
        .find(|&at| bytes[at..].starts_with(b"PK\x05\x06") && number(bytes, at + 20, 2) == Some((last - at) as u64))
        .ok_or(BROKEN)?;
    let total = number(bytes, end + 10, 2).ok_or(BROKEN)?;
    let start = number(bytes, end + 16, 4).ok_or(BROKEN)?;
    if total == 0xffff || start == 0xffff_ffff {
        return Err("This archive is in the Zip64 format, which isn't listed here.");
    }
    let mut out = Archive::default();
    let mut at = start as usize;
    for _ in 0..total {
        let entry = bytes.get(at..end).filter(|b| b.starts_with(b"PK\x01\x02"));
        let field = |place, len| number(entry?, place, len).map(|n| n as usize);
        let (Some(size), Some(name), Some(extra), Some(comment)) =
            (field(24, 4), field(28, 2), field(30, 2), field(32, 2))
        else {
            out.cut = true;
            break;
        };
        let Some(name) = bytes[..end].get(at + 46..at + 46 + name) else {
            out.cut = true;
            break;
        };
        at += 46 + name.len() + extra + comment;
        if at > end {
            out.cut = true;
            break;
        }
        let name = String::from_utf8_lossy(name);
        out.push(&name, size as u64, name.ends_with('/'));
    }
    if out.entries.is_empty() && out.cut { Err(BROKEN) } else { Ok(out) }
}

fn tar(bytes: &[u8]) -> Archive {
    const BLOCK: usize = 512;
    let text = |part: &[u8]| {
        let end = part.iter().position(|b| *b == 0).unwrap_or(part.len());
        String::from_utf8_lossy(&part[..end]).into_owned()
    };
    let mut out = Archive::default();
    let mut long: Option<String> = None;
    let mut at = 0_usize;
    while let Some(head) = bytes.get(at..at.saturating_add(BLOCK)) {
        if head.iter().all(|b| *b == 0) {
            return out;
        }
        // Sizes from 8 GB on are written in another way, and no such file gets here.
        let Ok(size) = u64::from_str_radix(text(&head[124..136]).trim(), 8) else { break };
        let from = at + BLOCK;
        let to = usize::try_from(size).ok().and_then(|size| from.checked_add(size));
        let body = to.and_then(|to| bytes.get(from..to));
        match head[156] {
            // GNU puts a long name into an entry of its own.
            b'L' => long = body.map(|b| text(&b[..b.len().min(MAX_NAME * 4)])),
            // So does POSIX, as `17 path=…`.
            b'x' => {
                let fields = body.map(|b| String::from_utf8_lossy(&b[..b.len().min(64 * 1024)]).into_owned());
                let path = |line: &str| Some(line.split_once(" path=")?.1.to_string());
                long = fields.and_then(|f| f.lines().find_map(path)).or(long);
            }
            b'g' | b'K' => {}
            kind => {
                let (name, prefix) = (text(&head[..100]), text(&head[345..500]));
                // Old GNU archives have times where others have the start of the name.
                let posix = head[257..263] == *b"ustar\0" && !prefix.is_empty();
                let name = long.take().unwrap_or(if posix { format!("{prefix}/{name}") } else { name });
                out.push(&name, size, kind == b'5' || name.ends_with('/'));
            }
        }
        let Some(to) = to.filter(|_| body.is_some()) else { break };
        at = to.next_multiple_of(BLOCK);
    }
    out.cut = true;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zipped(names: &[(&str, u32)]) -> Vec<u8> {
        let (mut out, mut dir) = (b"PK\x03\x04 the files themselves".to_vec(), vec![]);
        for (name, size) in names {
            let mut entry = vec![0; 46];
            entry[..4].copy_from_slice(b"PK\x01\x02");
            entry[24..28].copy_from_slice(&size.to_le_bytes());
            entry[28..30].copy_from_slice(&(name.len() as u16).to_le_bytes());
            entry.extend(name.as_bytes());
            dir.extend(entry);
        }
        let mut end = vec![0; 22];
        end[..4].copy_from_slice(b"PK\x05\x06");
        end[10..12].copy_from_slice(&(names.len() as u16).to_le_bytes());
        end[16..20].copy_from_slice(&(out.len() as u32).to_le_bytes());
        out.extend(dir);
        out.extend(end);
        out
    }

    fn tarred(name: &str, kind: u8, body: &[u8]) -> Vec<u8> {
        let mut head = vec![0; 512];
        head[..name.len()].copy_from_slice(name.as_bytes());
        head[124..135].copy_from_slice(format!("{:011o}", body.len()).as_bytes());
        head[156] = kind;
        head[257..263].copy_from_slice(b"ustar\0");
        head.extend(body);
        head.resize(head.len().next_multiple_of(512), 0);
        head
    }

    fn names(archive: &Archive) -> Vec<(&str, u64, bool)> {
        archive.entries.iter().map(|e| (&*e.name, e.size, e.folder)).collect()
    }

    #[test]
    fn a_zip_is_listed_from_its_directory() {
        let list = list(&zipped(&[("src/", 0), ("src/main.rs", 1234)])).unwrap();
        assert_eq!(names(&list), [("src/", 0, true), ("src/main.rs", 1234, false)]);
        assert!(!list.cut);
    }

    #[test]
    fn zip_comments_do_not_hide_files_or_run_past_the_directory() {
        let mut bytes = zipped(&[("notes", 17)]);
        let end = bytes.len() - 22;
        let comment = b"before PK\x05\x06 and another twenty-four bytes";
        bytes[end + 20..].copy_from_slice(&(comment.len() as u16).to_le_bytes());
        bytes.extend(comment);
        assert_eq!(names(&list(&bytes).unwrap()), [("notes", 17, false)]);
        assert!(list(&bytes[..bytes.len() - 1]).is_err());
        let start = number(&bytes, end + 16, 4).unwrap() as usize;
        bytes[start + 32] = 1;
        assert!(list(&bytes).is_err());
    }

    #[test]
    fn a_tar_is_listed_with_long_names() {
        let long = "deep/".repeat(30) + "file";
        let mut bytes = tarred("src", b'5', b"");
        bytes.extend(tarred("a.txt", b'0', b"hello"));
        bytes.extend(tarred("././@LongLink", b'L', long.as_bytes()));
        bytes.extend(tarred("deep/", b'0', b"x"));
        bytes.extend(tarred("pax", b'x', b"17 path=better\n"));
        bytes.extend(tarred("worse", b'0', b""));
        bytes.extend([0; 1024]);
        let list = list(&bytes).unwrap();
        let expected = [("src", 0, true), ("a.txt", 5, false), (&*long, 1, false), ("better", 0, false)];
        assert_eq!(names(&list), expected);
        assert!(!list.cut);
    }

    #[test]
    fn cut_off_and_changed_bytes_do_no_harm() {
        let mut both = [zipped(&[("a", 1), ("b", 2)]), tarred("a.txt", b'0', &[7; 600])];
        for bytes in &mut both {
            for end in 0..bytes.len() {
                let _ = list(&bytes[..end]);
            }
            for at in 0..bytes.len() {
                let was = std::mem::replace(&mut bytes[at], 0xff);
                let _ = list(bytes);
                bytes[at] = was;
            }
        }
        assert!(list(b"").is_err());
        assert!(list(&both[1][..700]).unwrap().cut);
    }
}
