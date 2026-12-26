//! Files of a repository that are more than text, from their bytes to plain data.
//!
//! A file is untrusted: every kind has a limit on what it reads, and a broken one gives a message.

pub mod archive;
pub mod csv;
pub mod fields;
pub mod font;
pub mod hex;
pub mod lfs;
pub mod notebook;

use base64::{Engine, prelude::BASE64_STANDARD};

/// Bytes from GitHub's answers and from notebooks, which break the lines of their base64.
pub fn decode(text: &str) -> Option<Vec<u8>> {
    let bytes: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    BASE64_STANDARD.decode(bytes).ok()
}
