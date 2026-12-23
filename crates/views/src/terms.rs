//! GitHub's search text, one term at a time, such as `is:open label:"good first issue" crash`.

use std::ops::Range;

/// Where the terms are. A space inside quotes doesn't end one.
fn ranges(text: &str) -> Vec<Range<usize>> {
    let (mut out, mut start, mut quoted) = (vec![], None, false);
    for (i, c) in text.char_indices() {
        if c.is_whitespace() && !quoted {
            out.extend(start.take().map(|from| from..i));
            continue;
        }
        quoted ^= c == '"';
        start.get_or_insert(i);
    }
    out.extend(start.map(|from| from..text.len()));
    out
}

pub fn terms(text: &str) -> impl Iterator<Item = &str> {
    ranges(text).into_iter().map(|at| &text[at])
}

/// `label` and `bug` of `label:bug`, but nothing of `-label:bug`, which asks for something else.
fn pair(term: &str) -> Option<(&str, &str)> {
    let (key, value) = term.split_once(':')?;
    (!key.is_empty() && key.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-') && !key.starts_with('-'))
        .then_some((key, value))
}

fn has_key(term: &str, key: &str) -> bool {
    pair(term).is_some_and(|(k, _)| k.eq_ignore_ascii_case(key))
}

/// What the text says after `key:`, without quotes.
pub fn values(text: &str, key: &str) -> Vec<String> {
    let of_key = terms(text).filter(|term| has_key(term, key));
    of_key.filter_map(|term| pair(term).map(|(_, value)| value.replace('"', ""))).collect()
}

/// `key:value`, with quotes if the value needs them.
pub fn term(key: &str, value: &str) -> String {
    let plain = !value.is_empty() && !value.contains(|c: char| c.is_whitespace() || "\"(),".contains(c));
    if plain { format!("{key}:{value}") } else { format!("{key}:\"{}\"", value.replace('"', "")) }
}

/// Puts `new` where the first of the `old` terms is, and takes all of those away.
pub fn replace(text: &str, old: impl Fn(&str) -> bool, new: &[String]) -> String {
    let (mut out, mut put): (Vec<&str>, bool) = (vec![], false);
    for term in terms(text) {
        if !old(term) {
            out.push(term);
        } else if !std::mem::replace(&mut put, true) {
            out.extend(new.iter().map(String::as_str));
        }
    }
    if !put {
        out.extend(new.iter().map(String::as_str));
    }
    out.join(" ")
}

/// Replaces everything the text says about `key`, with `no:key` too.
pub fn set(text: &str, key: &str, new: &[String]) -> String {
    let nothing = format!("no:{key}");
    replace(text, |term| has_key(term, key) || term.eq_ignore_ascii_case(&nothing), new)
}

/// Whether the text asks for what has no `key`.
pub fn wants_none(text: &str, key: &str) -> bool {
    terms(text).any(|term| term.eq_ignore_ascii_case(&format!("no:{key}")))
}

fn state_of(term: &str) -> Option<&str> {
    let (key, value) = pair(term)?;
    let state = ["open", "closed", "merged"].into_iter().find(|s| s.eq_ignore_ascii_case(value));
    state.filter(|_| key.eq_ignore_ascii_case("is") || key.eq_ignore_ascii_case("state"))
}

/// `open`, `closed` or `merged`, if the text asks for one.
pub fn state(text: &str) -> Option<&str> {
    terms(text).find_map(state_of)
}

pub fn with_state(text: &str, state: &str) -> String {
    replace(text, |term| state_of(term).is_some(), &[format!("state:{state}")])
}

/// The text without its order.
pub fn without_sort(text: &str) -> String {
    set(text, "sort", &[])
}

fn kind_of(term: &str) -> Option<bool> {
    let (key, value) = pair(term)?;
    match value.to_ascii_lowercase().as_str() {
        _ if !["is", "type"].iter().any(|k| key.eq_ignore_ascii_case(k)) => None,
        "pr" | "pull-request" => Some(true),
        "issue" => Some(false),
        _ => None,
    }
}

/// Takes `is:pr` or `is:issue` out of the text, and says which it was: true for pull requests.
pub fn split_kind(text: &str) -> (String, Option<bool>) {
    (replace(text, |term| kind_of(term).is_some(), &[]), terms(text).find_map(kind_of))
}

pub fn without_repo(text: &str) -> String {
    replace(text, |term| has_key(term, "repo"), &[])
}

/// The values in the text, which github.com draws in blue.
pub fn colored(text: &str) -> Vec<Range<usize>> {
    let value = |at: Range<usize>| {
        let term = &text[at.clone()];
        let (_, value) = pair(term.strip_prefix('-').unwrap_or(term))?;
        (!value.is_empty()).then(|| at.end - value.len()..at.end)
    };
    ranges(text).into_iter().filter_map(value).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_hold_terms_together() {
        let text = "  is:open label:\"good first issue\"  späť \"a b\"";
        assert_eq!(terms(text).collect::<Vec<_>>(), ["is:open", "label:\"good first issue\"", "späť", "\"a b\""]);
        assert_eq!(values(text, "label"), ["good first issue"]);
        assert_eq!(values("Label:a -label:b label:c,d", "label"), ["a", "c,d"]);
        assert_eq!((term("label", "bug"), term("label", "a b")), ("label:bug".into(), "label:\"a b\"".into()));
        assert_eq!(terms("label:\"unclosed one").count(), 1);
    }

    #[test]
    fn a_filter_replaces_its_own_terms_only() {
        let text = "state:open label:a crash -label:x label:b author:ada";
        let two = [term("label", "c"), term("label", "d e")];
        assert_eq!(set(text, "label", &two), "state:open label:c label:\"d e\" crash -label:x author:ada");
        assert_eq!(set(text, "label", &[]), "state:open crash -label:x author:ada");
        assert_eq!(set(text, "milestone", &["no:milestone".into()]), format!("{text} no:milestone"));
        assert_eq!(set("no:label a", "label", &["label:b".into()]), "label:b a");
        assert!(wants_none("no:label a", "label") && !wants_none("no:label a", "assignee"));
    }

    #[test]
    fn knows_the_state_and_changes_it() {
        assert_eq!((state("is:open a"), state("state:closed"), state("is:merged"), state("is:draft")), {
            (Some("open"), Some("closed"), Some("merged"), None)
        });
        assert_eq!(with_state("is:open is:closed foo", "closed"), "state:closed foo");
        assert_eq!(with_state("author:@me", "open"), "author:@me state:open");
        assert_eq!(without_sort("a sort:updated-desc b"), "a b");
    }

    #[test]
    fn knows_which_list_a_search_is_for() {
        assert_eq!(split_kind("is:pr is:open"), ("is:open".into(), Some(true)));
        assert_eq!(split_kind("repo:a/b type:issue x"), ("repo:a/b x".into(), Some(false)));
        assert_eq!(split_kind("is:open"), ("is:open".into(), None));
        assert_eq!(without_repo("repo:a/b x"), "x");
    }

    #[test]
    fn colors_values() {
        let text = "is:pr -label:\"a b\" https:// crash é author:";
        let parts: Vec<_> = colored(text).into_iter().map(|at| &text[at]).collect();
        assert_eq!(parts, ["pr", "\"a b\"", "//"]);
    }
}
