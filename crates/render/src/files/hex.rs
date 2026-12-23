//! The start of any file, as bytes.

/// Bytes that are shown.
pub const MAX_BYTES: usize = 64 * 1024;
pub const PER_LINE: usize = 16;

/// Lines such as `00000010  50 4b 03 04 …  PK..`.
pub fn lines(bytes: &[u8]) -> Vec<String> {
    let line = |(i, part): (usize, &[u8])| {
        let mut out = format!("{:08x} ", i * PER_LINE);
        for at in 0..PER_LINE {
            if at % 8 == 0 {
                out.push(' ');
            }
            match part.get(at) {
                Some(byte) => out.push_str(&format!("{byte:02x} ")),
                None => out.push_str("   "),
            }
        }
        out.push(' ');
        out.extend(part.iter().map(|b| if (0x20..0x7f).contains(b) { *b as char } else { '.' }));
        out
    };
    bytes[..bytes.len().min(MAX_BYTES)].chunks(PER_LINE).enumerate().map(line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_line_up_with_their_letters() {
        let lines = lines(b"PK\x03\x04 and some more\xff");
        assert_eq!(lines[0], "00000000  50 4b 03 04 20 61 6e 64  20 73 6f 6d 65 20 6d 6f  PK.. and some mo");
        assert_eq!(lines[1].find("re."), lines[0].find("PK"));
        assert!(super::lines(&[]).is_empty());
    }

    #[test]
    fn only_the_start_is_shown() {
        assert_eq!(lines(&vec![0; 1_000_000]).len(), MAX_BYTES / PER_LINE);
    }
}
