//! Links of a Markdown file to other files of its repository, as full addresses.

/// Where a Markdown file is. GitHub's HTML keeps links such as `docs/setup.md` as they were written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePlace {
    repo: String,
    rev: String,
    folder: String,
}

impl FilePlace {
    /// An empty `rev` is the default branch.
    pub fn new(repo: &str, rev: &str, path: &str) -> Self {
        Self {
            repo: repo.into(),
            rev: if rev.is_empty() { "HEAD".into() } else { rev.into() },
            folder: path.rsplit_once('/').map_or("", |(folder, _)| folder).into(),
        }
    }

    /// The page that a link leads to. `None` if it's a full address already, or a place in the same file.
    pub fn link(&self, link: &str) -> Option<String> {
        // As one part, or a branch with a `/` in it can't be told from the path.
        self.resolve("blob", &encoded(&self.rev, false), link)
    }

    /// The file of a picture, in the same way.
    pub fn picture(&self, src: &str) -> Option<String> {
        self.resolve("raw", &encoded(&self.rev, true), src)
    }

    fn resolve(&self, kind: &str, rev: &str, link: &str) -> Option<String> {
        let link = link.trim();
        let has_scheme = link.split(['/', '?', '#']).next().is_some_and(|start| start.contains(':'));
        if link.is_empty() || link.starts_with(['#', '?']) || link.starts_with("//") || has_scheme {
            return None;
        }
        let (path, rest) = link.split_at(link.find(['?', '#']).unwrap_or(link.len()));
        let from_top = path.strip_prefix('/');
        // `/owner/name/issues` leads to that page, any other `/` to the top of the repository.
        if from_top.is_some_and(|path| path.strip_prefix(&self.repo).is_some_and(|rest| rest.starts_with('/'))) {
            return Some(format!("https://github.com{link}"));
        }
        let folder = if from_top.is_some() { String::new() } else { encoded(&self.folder, true) };
        // `../../issues` is a common way to a page of the repository, so `..` may leave the files.
        let mut parts: Vec<&str> = self.repo.split('/').chain([kind]).chain(rev.split('/')).collect();
        for part in folder.split('/').chain(path.split('/')) {
            match part {
                "" | "." => {}
                ".." => drop(parts.pop()),
                _ => parts.push(part),
            }
        }
        Some(format!("https://github.com/{}{rest}", parts.join("/")))
    }
}

/// Names as they go into an address.
fn encoded(text: &str, keep_slash: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte.into()),
            b'/' if keep_slash => out.push('/'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_lead_to_files_beside_the_document() {
        let top = FilePlace::new("acme/rocket", "main", "README.md");
        let link = |to: &str| top.link(to).unwrap();
        assert_eq!(link("docs/setup.md"), "https://github.com/acme/rocket/blob/main/docs/setup.md");
        assert_eq!(link("./docs/a%20b.md#setup"), "https://github.com/acme/rocket/blob/main/docs/a%20b.md#setup");
        assert_eq!(link("docs/"), "https://github.com/acme/rocket/blob/main/docs");
        assert_eq!(link("../../issues?q=is:open"), "https://github.com/acme/rocket/issues?q=is:open");
        assert_eq!(link("/acme/rocket/wiki"), "https://github.com/acme/rocket/wiki");

        let deep = FilePlace::new("acme/rocket", "", "docs/my guides/start.md");
        assert_eq!(deep.link("../faq.md").unwrap(), "https://github.com/acme/rocket/blob/HEAD/docs/faq.md");
        assert_eq!(deep.link("next.md").unwrap(), "https://github.com/acme/rocket/blob/HEAD/docs/my%20guides/next.md");
        assert_eq!(deep.link("/LICENSE").unwrap(), "https://github.com/acme/rocket/blob/HEAD/LICENSE");
    }

    #[test]
    fn a_branch_with_a_slash_stays_one_part_of_a_link() {
        let place = FilePlace::new("acme/rocket", "feat/gimbal", "README.md");
        assert_eq!(place.link("a.md").unwrap(), "https://github.com/acme/rocket/blob/feat%2Fgimbal/a.md");
        assert_eq!(place.picture("a.png").unwrap(), "https://github.com/acme/rocket/raw/feat/gimbal/a.png");
    }

    #[test]
    fn full_addresses_and_places_in_the_file_stay() {
        let place = FilePlace::new("acme/rocket", "main", "README.md");
        for link in ["https://example.com/a.md", "mailto:a@b.c", "//example.com/a", "#usage", "?tab=readme", ""] {
            assert_eq!(place.link(link), None, "{link}");
        }
    }
}
