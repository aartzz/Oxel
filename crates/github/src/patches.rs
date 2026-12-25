//! Fetching the patch behind an address on github.com. Only the API is asked, with the account's own login, so private
//! repositories work and nothing else is ever called.

use crate::http::{ApiError, Client};

/// The path in the API for an address of a pull request, a commit or a comparison. `None` for anything else.
///
/// The address may be a stranger's: only https, only github.com and the host it sends patches from, and what comes
/// after `?` or `#` isn't passed on.
pub fn patch_path(address: &str) -> Option<String> {
    let address = address.trim();
    let rest = strip_host(address, "https://github.com/")
        .or_else(|| strip_host(address, "https://patch-diff.githubusercontent.com/raw/"))?;
    let rest = rest.split(['?', '#']).next()?.trim_end_matches('/');
    let rest = rest.strip_suffix(".patch").or(rest.strip_suffix(".diff")).unwrap_or(rest);
    let parts: Vec<&str> = rest.split('/').collect();
    let fine = |part: &&str| {
        let known = part.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b));
        known && !part.is_empty() && !part.chars().all(|c| c == '.')
    };
    if !parts.iter().all(fine) {
        return None;
    }
    let sha = |text: &str| (7..=64).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit());
    match &parts[..] {
        [owner, repo, "commit", oid] | [owner, repo, "pull", _, "commits", oid] if sha(oid) => {
            Some(format!("/repos/{owner}/{repo}/commits/{oid}"))
        }
        [owner, repo, "pull", number] | [owner, repo, "pull", number, "files" | "commits" | "checks" | "changes"] => {
            let number: u64 = number.parse().ok()?;
            Some(format!("/repos/{owner}/{repo}/pulls/{number}"))
        }
        [owner, repo, "compare", range @ ..] if range.concat().contains("...") => {
            Some(format!("/repos/{owner}/{repo}/compare/{}", range.join("/")))
        }
        _ => None,
    }
}

fn strip_host<'a>(address: &'a str, host: &str) -> Option<&'a str> {
    let start = address.get(..host.len())?;
    start.eq_ignore_ascii_case(host).then(|| &address[host.len()..])
}

impl Client {
    /// The patch behind an address, as bytes: files aren't always UTF-8. Refuses more than `most` bytes.
    pub fn patch(&self, address: &str, most: usize) -> Result<Vec<u8>, ApiError> {
        let path = patch_path(address).ok_or_else(ApiError::elsewhere)?;
        self.way.patch(&path, most)
    }
}

#[cfg(test)]
mod tests {
    use super::patch_path;

    #[test]
    fn addresses_that_have_a_patch() {
        for (address, path) in [
            ("https://github.com/o/r/pull/7.patch", "/repos/o/r/pulls/7"),
            (" https://GitHub.com/o/r/pull/7/files?w=1#diff ", "/repos/o/r/pulls/7"),
            ("https://github.com/o/r/pull/7.diff", "/repos/o/r/pulls/7"),
            ("https://patch-diff.githubusercontent.com/raw/o/r/pull/7.patch", "/repos/o/r/pulls/7"),
            ("https://github.com/o/r.js/commit/0123abc.patch?token=secret", "/repos/o/r.js/commits/0123abc"),
            ("https://github.com/o/r/pull/7/commits/0123abcdef", "/repos/o/r/commits/0123abcdef"),
            ("https://github.com/o/r/compare/main...me:a/b.patch", "/repos/o/r/compare/main...me:a/b"),
        ] {
            assert_eq!(patch_path(address).as_deref(), Some(path), "{address}");
        }
    }

    #[test]
    fn nothing_else_is_asked() {
        for address in [
            "http://github.com/o/r/pull/7.patch",
            "https://github.com.evil.org/o/r/pull/7.patch",
            "https://github.com@evil.org/o/r/pull/7.patch",
            "https://evil.org/https://github.com/o/r/pull/7.patch",
            "https://github.com:8080/o/r/pull/7.patch",
            "https://raw.githubusercontent.com/o/r/pull/7.patch",
            "https://github.com/o/r/pull/x.patch",
            "https://github.com/o/r/pull/7/../../../user",
            "https://github.com/../r/pull/7",
            "https://github.com/o/r/pull/7%2F..%2Fx",
            "https://github.com/o/r/commit/main",
            "https://github.com/o/r/compare/main",
            "https://github.com/o/r",
            "file:///etc/passwd",
            "",
        ] {
            assert_eq!(patch_path(address), None, "{address}");
        }
    }
}
