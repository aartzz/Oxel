//! A repository's own autolinks (TICKET-12) in the text that Oxel draws. The text itself never changes.
//!
//! Only administrators may read the list. In what GitHub renders for everybody else, the links are there already.

use std::{ops::Range, rc::Rc};

use github::site::Autolink;
use gpui_kit::*;
use sync::{Priority, site};
use ui::{ActiveLook, color};

use crate::{
    hub::{Hub, hub, open_link},
    leave::is_web,
};

/// What people changed in the settings elsewhere shows up after this many seconds.
const FRESH: u64 = 6 * 3600;

pub type Autolinks = Option<Rc<Vec<Autolink>>>;

/// The saved list, for drawing.
pub fn of(account: u64, repo: &str, cx: &App) -> Autolinks {
    hub(cx).read(cx).saved(account, &site::autolinks(repo)).filter(|links: &Rc<Vec<_>>| !links.is_empty())
}

/// Fetches the list if the account may read it.
pub fn ask(hub: &Hub, account: u64, repo: &str) {
    let about = hub.saved::<github::models::Repository>(account, &sync::code::repository(repo));
    if about.is_some_and(|about| about.permissions.admin) {
        hub.engine.want(account, site::autolinks(repo), Priority::Background, FRESH);
    }
}

/// The repository whose page was saved under this key.
pub fn repo_of_key(key: &str) -> Option<&str> {
    let repo = key.strip_prefix("/repos/")?;
    (repo.split('/').count() == 2 && !repo.contains('?')).then_some(repo)
}

/// How much of `rest` is the number.
fn number(rest: &str, letters: bool) -> Option<usize> {
    let part = |c: char| if letters { c.is_ascii_alphanumeric() || c == '-' } else { c.is_ascii_digit() };
    let end = rest.find(|c| !part(c)).unwrap_or(rest.len());
    let found = rest[..end].trim_end_matches('-');
    let ends = !rest[found.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_');
    (!found.is_empty() && !found.starts_with('-') && ends).then_some(found.len())
}

/// The places in `text` that lead somewhere, in order. `before` is the letter in front of the text.
///
/// Whoever runs the repository wrote the addresses, so only those for the browser count.
pub fn find(text: &str, before: Option<char>, links: &[Autolink]) -> Vec<(Range<usize>, String)> {
    let usable: Vec<&Autolink> = links
        .iter()
        .filter(|link| !link.key_prefix.is_empty() && link.url_template.contains("<num>") && is_web(&link.url_template))
        .collect();
    let mut found = vec![];
    if !usable.iter().any(|link| text.contains(&link.key_prefix)) {
        return found;
    }
    let (mut last, mut done, mut word) = (before, 0, 0);
    for (at, c) in text.char_indices() {
        let inside = last.is_some_and(|c| c.is_alphanumeric() || c == '_');
        if c.is_whitespace() {
            word = at;
        }
        last = Some(c);
        // An address that somebody wrote out stays whole.
        if at < done || inside || text[word..at].contains("://") {
            continue;
        }
        let hits = usable.iter().filter_map(|link| {
            let rest = text[at..].strip_prefix(link.key_prefix.as_str())?;
            Some((link, link.key_prefix.len(), number(rest, link.is_alphanumeric)?))
        });
        if let Some((link, prefix, len)) = hits.max_by_key(|(_, prefix, _)| *prefix) {
            done = at + prefix + len;
            found.push((at..done, link.url_template.replace("<num>", &text[at + prefix..done])));
        }
    }
    found
}

/// Plain selectable text, such as a commit message or a description, with its links.
pub fn plain(id: impl Into<ElementId>, text: String, account: u64, repo: &str, cx: &App) -> AnyElement {
    let found = of(account, repo, cx).map(|links| find(&text, None, &links)).unwrap_or_default();
    let id = id.into();
    if found.is_empty() {
        return ui::RichText::plain(id, 0, text).into_any_element();
    }
    let blue = HighlightStyle { color: Some(color(cx.palette().fg_link)), ..Default::default() };
    let marks: Vec<_> = found.iter().map(|(range, _)| (range.clone(), blue)).collect();
    let links: Rc<[(Range<usize>, SharedString)]> =
        found.into_iter().map(|(range, url)| (range, url.into())).collect::<Vec<_>>().into();
    let styled = StyledText::new(text.clone()).with_highlights(marks);
    ui::RichText::styled(id, 0, text, styled)
        .with_links(
            links,
            Rc::new(move |url, background, window, cx| {
                if window.modifiers().alt {
                    cx.write_to_clipboard(ClipboardItem::new_string(url.to_string()));
                } else {
                    open_link(account, url, background, cx)
                }
            }),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn link(prefix: &str, url: &str, letters: bool) -> Autolink {
        Autolink { id: 1, key_prefix: prefix.into(), url_template: url.into(), is_alphanumeric: letters }
    }

    fn found(text: &str, links: &[Autolink]) -> Vec<(String, String)> {
        find(text, None, links).into_iter().map(|(range, url)| (text[range].to_string(), url)).collect()
    }

    #[test]
    fn numbers_become_links() {
        let links = [link("T-", "https://a.b/<num>", false), link("DOC-", "https://d.e/<num>?x=<num>", true)];
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(found("Fix T-12, é(T-3).", &links), [pair("T-12", "https://a.b/12"), pair("T-3", "https://a.b/3")]);
        assert_eq!(found("DOC-a1-b- ends", &links), [pair("DOC-a1-b", "https://d.e/a1-b?x=a1-b")]);
        for none in ["", "T-", "T-x", "T-12a", "T-12_", "FIT-12", "éT-1", "t-12", "https://x.y/T-12", "DOC--"] {
            assert_eq!(found(none, &links), [], "{none}");
        }
        assert_eq!(find("T-1", Some('a'), &links), []);
        assert_eq!(found("https://x.y T-1", &links).len(), 1);
    }

    #[test]
    fn the_longest_prefix_counts() {
        let links = [link("A-", "https://a.b/<num>", true), link("A-B-", "https://b.b/<num>", true)];
        assert_eq!(found("A-B-1", &links), [("A-B-1".to_string(), "https://b.b/1".to_string())]);
    }

    #[test]
    fn only_addresses_for_the_browser_open() {
        for url in ["file:///Applications/<num>", "javascript:<num>", "ssh://a/<num>", "<num>", "https://a.b/"] {
            assert_eq!(found("T-1", &[link("T-", url, false)]), [], "{url}");
        }
        assert_eq!(found("T-1", &[link("", "https://a.b/<num>", true)]), []);
    }

    #[test]
    fn only_the_page_of_a_repository_counts() {
        assert_eq!(repo_of_key("/repos/a/b"), Some("a/b"));
        assert_eq!(repo_of_key("/repos/a/b/pages"), None);
        assert_eq!(repo_of_key("/users/a"), None);
    }
}
