//! Git LFS pointer files. The pointer is metadata, never the object itself.

/// Original file length for a standard v1 SHA-256 pointer.
pub fn size(bytes: &[u8]) -> Option<u64> {
    pointer(bytes).map(|(_, size)| size)
}

/// Where a clone keeps the object with this checksum, from its `.git` folder on.
pub fn place(oid: &str) -> Option<String> {
    let fine = oid.len() == 64 && oid.bytes().all(|c| c.is_ascii_hexdigit());
    fine.then(|| format!("lfs/objects/{}/{}/{oid}", &oid[..2], &oid[2..4]))
}

/// The SHA-256 and the length of the original.
pub fn pointer(bytes: &[u8]) -> Option<(String, u64)> {
    if bytes.len() > 1024 {
        return None;
    }
    let mut lines = std::str::from_utf8(bytes).ok()?.lines();
    if lines.next()? != "version https://git-lfs.github.com/spec/v1" {
        return None;
    }
    let oid = lines.next()?.strip_prefix("oid sha256:")?;
    if oid.len() != 64 || !oid.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let length = lines.next()?.strip_prefix("size ")?;
    if lines.next().is_some() || !length.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((oid.to_ascii_lowercase(), length.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_size_is_distinct_from_the_length_of_the_pointer() {
        let pointer =
            format!("version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 4294967296\n", "a".repeat(64));
        assert_eq!(size(pointer.as_bytes()), Some(1 << 32));
        assert_eq!(size(pointer.replace('\n', "\r\n").as_bytes()), Some(1 << 32));
        assert_eq!(size(pointer.replace("4294967296", "0").as_bytes()), Some(0));
        for bad in [
            pointer.replace("/v1", "/v2"),
            pointer.replace("aaaa", "zzzz"),
            pointer.replace("aaaaaaaa", ""),
            pointer.replace("4294967296", "-1"),
            pointer.replace("4294967296", "18446744073709551616"),
            pointer.clone() + "more\n",
            pointer + &" ".repeat(1024),
        ] {
            assert_eq!(size(bad.as_bytes()), None);
        }
        assert_eq!(size(&[0xff]), None);
        assert_eq!(place(&"ab".repeat(32)).unwrap(), format!("lfs/objects/ab/ab/{}", "ab".repeat(32)));
        assert_eq!(place("../../x"), None);
    }
}
