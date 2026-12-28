//! Looking inside a zip file without unpacking it. Nothing here writes to the disk, so a name such
//! as `../../x` is only ever shown.

use std::io::Read;

use flate2::{Crc, read::DeflateDecoder};

const MAX_ENTRIES: u64 = 100_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    pub size: u64,
    packed: u64,
    method: u16,
    crc: u32,
    /// Where its own header starts.
    at: u64,
    locked: bool,
}

pub struct Archive {
    bytes: Vec<u8>,
    /// Files only, in the order of their names.
    pub members: Vec<Member>,
}

fn int(bytes: &[u8], at: usize, len: usize) -> Option<u64> {
    let piece = bytes.get(at..at.checked_add(len)?)?;
    Some(piece.iter().rev().fold(0, |n, b| n << 8 | u64::from(*b)))
}

/// A ZIP comment is arbitrary bytes and can contain the end signature.
/// Both artifact and repository listings need the declared comment to fit exactly.
pub(crate) fn zip_end(bytes: &[u8]) -> Option<usize> {
    let last = bytes.len().checked_sub(22)?;
    (last.saturating_sub(0xffff)..=last)
        .rev()
        .find(|&at| bytes[at..].starts_with(b"PK\x05\x06") && int(bytes, at + 20, 2) == Some((last - at) as u64))
}

/// How many files there are, and where their list starts.
fn list_at(bytes: &[u8]) -> Option<(u64, u64)> {
    let end = zip_end(bytes)?;
    let (count, start) = (int(bytes, end + 10, 2)?, int(bytes, end + 16, 4)?);
    // Big archives keep the real numbers in a second place.
    if (count == 0xffff || start == 0xffff_ffff)
        && let Some(locator) = end.checked_sub(20).filter(|&i| bytes[i..].starts_with(b"PK\x06\x07"))
    {
        let at = usize::try_from(int(bytes, locator + 8, 8)?).ok()?;
        return Some((int(bytes, at.checked_add(32)?, 8)?, int(bytes, at.checked_add(48)?, 8)?));
    }
    Some((count, start))
}

fn member(bytes: &[u8], at: usize) -> Option<(Member, usize)> {
    if !bytes.get(at..)?.starts_with(b"PK\x01\x02") {
        return None;
    }
    let field = |offset, len| int(bytes, at + offset, len);
    let (name, extra, remark) = (field(28, 2)? as usize, field(30, 2)? as usize, field(32, 2)? as usize);
    let text = String::from_utf8_lossy(bytes.get(at + 46..at + 46 + name)?).into_owned();
    let mut found = Member {
        name: text,
        size: field(24, 4)?,
        packed: field(20, 4)?,
        method: field(10, 2)? as u16,
        crc: field(16, 4)? as u32,
        at: field(42, 4)?,
        locked: field(8, 2)? & 1 == 1,
    };
    // Numbers that don't fit are in the extra part, one after the other.
    let mut from = at.checked_add(46)?.checked_add(name)?;
    let to = from.checked_add(extra)?;
    while from.checked_add(4).is_some_and(|end| end <= to) {
        let (kind, len) = (int(bytes, from, 2)?, int(bytes, from + 2, 2)? as usize);
        let field_end = from.checked_add(4)?.checked_add(len)?;
        if field_end > to {
            return None;
        }
        if kind == 1 {
            let mut next = from + 4;
            for number in [&mut found.size, &mut found.packed, &mut found.at] {
                if *number == 0xffff_ffff {
                    if next.checked_add(8).is_none_or(|end| end > field_end) {
                        return None;
                    }
                    *number = int(bytes, next, 8)?;
                    next += 8;
                }
            }
        }
        from = field_end;
    }
    Some((found, to.checked_add(remark)?))
}

impl Archive {
    pub fn open(bytes: Vec<u8>) -> Result<Self, String> {
        let broken = || "This file is no zip, or it broke on the way.".to_string();
        let (count, start) = list_at(&bytes).ok_or_else(broken)?;
        if count > MAX_ENTRIES {
            return Err("This zip has too many files to show here.".into());
        }
        let mut at = usize::try_from(start).map_err(|_| broken())?;
        let mut members = vec![];
        for _ in 0..count {
            let (found, next) = member(&bytes, at).ok_or_else(broken)?;
            if !found.name.ends_with('/') {
                members.push(found);
            }
            at = next;
        }
        members.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(Self { bytes, members })
    }

    /// One file. `most` guards against small archives that unpack to something huge.
    pub fn read(&self, index: usize, most: u64) -> Result<Vec<u8>, String> {
        let member = self.members.get(index).ok_or("This file isn't in the zip.")?;
        if member.locked {
            return Err("This file is locked with a password.".into());
        }
        if member.size > most {
            return Err("This file is too large to show here.".into());
        }
        if member.method == 0 && member.packed != member.size {
            return Err("This file broke on the way.".into());
        }
        let packed = || {
            let at = usize::try_from(member.at).ok()?;
            if !self.bytes.get(at..)?.starts_with(b"PK\x03\x04") {
                return None;
            }
            let from = at.checked_add(30)?.checked_add(int(&self.bytes, at.checked_add(26)?, 2)? as usize)?;
            let from = from.checked_add(int(&self.bytes, at.checked_add(28)?, 2)? as usize)?;
            self.bytes.get(from..from.checked_add(usize::try_from(member.packed).ok()?)?)
        };
        let packed = packed().ok_or("This file broke on the way.")?;
        let mut out = vec![];
        match member.method {
            0 => out.extend_from_slice(packed),
            8 => drop(
                DeflateDecoder::new(packed)
                    .take(most.saturating_add(1))
                    .read_to_end(&mut out)
                    .map_err(|e| e.to_string())?,
            ),
            _ => return Err("Oxel doesn't know how this file is packed.".into()),
        }
        let mut crc = Crc::new();
        crc.update(&out);
        if crc.sum() != member.crc || out.len() as u64 != member.size {
            return Err("This file broke on the way.".into());
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made with Python's `zipfile`: `a/b.txt` packed, `../../x` as it is, and an empty folder.
    const ZIP: &str = include_str!("../tests/data/small-zip.hex");

    fn zip() -> Vec<u8> {
        let hex = ZIP.trim();
        (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()).collect()
    }

    #[test]
    fn lists_and_reads_files() {
        let archive = Archive::open(zip()).unwrap();
        let names: Vec<_> = archive.members.iter().map(|m| (m.name.as_str(), m.size)).collect();
        assert_eq!(names, [("../../x", 4), ("a/b.txt", 600)]);
        assert_eq!(archive.read(0, 10).unwrap(), b"out!");
        assert_eq!(archive.read(1, 600).unwrap(), "hello ".repeat(100).as_bytes());
        assert!(archive.read(1, 599).unwrap_err().contains("too large"));
        assert!(archive.read(2, 9).is_err());
    }

    #[test]
    fn a_signature_in_the_comment_does_not_hide_an_artifact() {
        let mut bytes = zip();
        let comment = b"PK\x05\x06 is the end signature of the file";
        bytes.truncate(bytes.len() - 2);
        bytes.extend((comment.len() as u16).to_le_bytes());
        bytes.extend(comment);
        assert_eq!(Archive::open(bytes).unwrap().read(0, 4).unwrap(), b"out!");
    }

    #[test]
    fn broken_files_give_an_error() {
        assert!(Archive::open(vec![]).is_err() && Archive::open(b"hello, this is no zip at all".to_vec()).is_err());
        let good = zip();
        for cut in 0..good.len() {
            let _ = Archive::open(good[cut..].to_vec());
            let _ = Archive::open(good[..cut].to_vec());
        }
        for i in 0..good.len() {
            let mut bad = good.clone();
            bad[i] ^= 0xff;
            if let Ok(archive) = Archive::open(bad) {
                for n in 0..archive.members.len() {
                    let _ = archive.read(n, 1000);
                }
            }
        }
    }
}
