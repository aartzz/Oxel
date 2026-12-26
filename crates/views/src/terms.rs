//! GitHub's search text, one term at a time, such as `is:open label:"good first issue" crash`.
//!
//! What stands in brackets is one term that nothing here looks into. `AND` and `OR` join terms, in capitals only:
//! GitHub looks for "or" as a word. A space counts as `AND`, which goes before `OR`. So in `repo:a/b x OR y` the
//! repository says nothing about `y`, and whoever adds terms to a search has to put it in brackets: see `guarded`.

use std::{collections::HashMap, ops::Range};

/// What github.com's "Active" asks for. GitHub has no word for it.
pub const ACTIVE: &str = "(category:planned OR category:started)";

/// Where each opening bracket is, and the end of its closing one. Those without a partner are left out.
fn brackets(text: &str) -> HashMap<usize, usize> {
    let (mut pairs, mut open, mut quoted) = (HashMap::new(), vec![], false);
    for (i, c) in text.char_indices() {
        quoted ^= c == '"';
        match c {
            '(' if !quoted => open.push(i),
            ')' if !quoted => pairs.extend(open.pop().map(|from| (from, i + 1))),
            _ => {}
        }
    }
    pairs
}

/// Where the terms are. A space inside quotes or brackets doesn't end one.
fn ranges(text: &str) -> Vec<Range<usize>> {
    let pairs = brackets(text);
    let (mut out, mut start, mut quoted, mut inside) = (vec![], None, false, 0);
    for (i, c) in text.char_indices() {
        if i < inside {
            continue;
        }
        let begins = !quoted && start.is_none_or(|from| &text[from..i] == "-");
        if let Some(end) = pairs.get(&i).filter(|_| begins) {
            start.get_or_insert(i);
            inside = *end;
            continue;
        }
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

fn joins(term: &str) -> bool {
    matches!(term, "AND" | "OR")
}

/// Whether an `OR` outside of brackets splits the text.
fn is_split(text: &str) -> bool {
    terms(text).any(|term| term == "OR")
}

/// The text so that more terms can stand beside it and count for all of it. The order stays outside of the brackets.
pub fn guarded(text: &str) -> String {
    if !is_split(text) {
        return text.trim().into();
    }
    let (order, rest): (Vec<_>, Vec<_>) = terms(text).partition(|term| has_key(term, "sort"));
    let rest = tidy(rest).join(" ");
    let rest = if is_split(&rest) { format!("({rest})") } else { rest };
    [vec![rest.as_str()], order].concat().join(" ").trim().into()
}

/// Takes away each `AND` and `OR` that has lost what it joined.
fn tidy(terms: Vec<&str>) -> Vec<&str> {
    let mut out: Vec<&str> = vec![];
    for term in terms {
        if !joins(term) || out.last().is_some_and(|last| !joins(last)) {
            out.push(term);
        }
    }
    if out.last().is_some_and(|last| joins(last)) {
        out.pop();
    }
    out
}

/// Puts `new` where the first of the `old` terms is, and takes all of those away.
/// If an `OR` splits the text, `new` goes behind it, so that it counts for both sides.
pub fn replace(text: &str, old: impl Fn(&str) -> bool, new: &[String]) -> String {
    let split = is_split(text);
    let (mut out, mut put): (Vec<&str>, bool) = (vec![], false);
    for term in terms(text) {
        if !old(term) {
            out.push(term);
        } else if !std::mem::replace(&mut put, true) && !split {
            out.extend(new.iter().map(String::as_str));
        }
    }
    if put {
        out = tidy(out);
    }
    if new.is_empty() || (put && !split) {
        return out.join(" ");
    }
    format!("{} {}", guarded(&out.join(" ")), new.join(" ")).trim().into()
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

fn is_active(term: &str) -> bool {
    let inside = term.strip_prefix('(').and_then(|t| t.strip_suffix(')')).unwrap_or_default();
    let words: Vec<_> = inside.split_whitespace().collect();
    matches!(words[..], ["category:planned", "OR", "category:started"] | ["category:started", "OR", "category:planned"])
}

/// The state that a term asks for.
pub fn state_of(term: &str) -> Option<&str> {
    if is_active(term) {
        return Some("active");
    }
    let (key, value) = pair(term)?;
    let state = ["open", "closed", "merged"].into_iter().find(|s| s.eq_ignore_ascii_case(value));
    state.filter(|_| key.eq_ignore_ascii_case("is") || key.eq_ignore_ascii_case("state"))
}

/// `open`, `active`, `closed` or `merged`, if the text asks for one.
pub fn state(text: &str) -> Option<&str> {
    terms(text).find_map(state_of)
}

pub fn with_state(text: &str, state: &str) -> String {
    let new = if state == "active" { ACTIVE.into() } else { format!("state:{state}") };
    replace(text, |term| state_of(term).is_some(), &[new])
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
/// If an `OR` stands between both, they stay where they are.
pub fn split_kind(text: &str) -> (String, Option<bool>) {
    let mut kinds = terms(text).filter_map(kind_of);
    let first = kinds.next();
    if is_split(text) && kinds.any(|kind| Some(kind) != first) {
        return (text.into(), first);
    }
    (replace(text, |term| kind_of(term).is_some(), &[]), terms(text).find_map(kind_of))
}

pub fn without_repo(text: &str) -> String {
    replace(text, |term| has_key(term, "repo"), &[])
}

/// Where the words are, those in brackets too.
fn words(text: &str) -> Vec<Range<usize>> {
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

/// Whether the text has words to look for, besides filters and what is left out.
pub fn has_words(text: &str) -> bool {
    let mut stack = vec![text];
    while let Some(part) = stack.pop() {
        for term in terms(part) {
            if term.starts_with('(') && term.ends_with(')') {
                let pairs = brackets(term);
                let (mut start, mut end) = (0, term.len());
                while pairs.get(&start) == Some(&end) {
                    start += 1;
                    end -= 1;
                }
                if start > 0 {
                    stack.push(&term[start..end]);
                    continue;
                }
            }
            let filter = pair(term).is_some_and(|(_, value)| !value.is_empty());
            if term.contains(char::is_alphanumeric)
                && !term.starts_with('-')
                && !filter
                && !joins(term)
                && term != "NOT"
            {
                return true;
            }
        }
    }
    false
}

/// The values in the text, which github.com draws in blue.
pub fn colored(text: &str) -> Vec<Range<usize>> {
    let count = |word: &str, c| word.matches(c).count();
    let value = |at: Range<usize>| {
        let mut term = text[at.clone()].trim_start_matches(['(', '-']);
        let mut end = at.end;
        // Only a bracket that opened before this word isn't a part of it.
        while term.ends_with(')') && count(term, ')') > count(term, '(') {
            term = &term[..term.len() - 1];
            end -= 1;
        }
        let (_, value) = pair(term)?;
        (!value.is_empty()).then(|| end - value.len()..end)
    };
    words(text).into_iter().filter_map(value).collect()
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
        let text = "(label:\"a)\" OR (is:pr AND -no:label)) x:f(1)";
        let parts: Vec<_> = colored(text).into_iter().map(|at| &text[at]).collect();
        assert_eq!(parts, ["\"a)\"", "pr", "label", "f(1)"]);
    }

    #[test]
    fn filters_are_no_words() {
        for text in [
            "",
            "is:open label:\"good first issue\"",
            "-crash is:open",
            "(is:open OR is:closed)",
            "- ()",
            "-(crash OR freeze)",
        ] {
            assert!(!has_words(text), "{text}");
        }
        for text in ["crash", "is:open crash", "(label:a OR crash)", "\"exact words\"", "panic: at start"] {
            assert!(has_words(text), "{text}");
        }
    }

    #[test]
    fn brackets_are_one_term_however_deep() {
        let text = "is:open ((label:a OR label:\"b )\") AND (no:milestone OR (x y))) -(label:c d) crash";
        let deep = "((label:a OR label:\"b )\") AND (no:milestone OR (x y)))";
        assert_eq!(terms(text).collect::<Vec<_>>(), ["is:open", deep, "-(label:c d)", "crash"]);
        assert!(values(text, "label").is_empty() && !wants_none(text, "milestone"));
        assert_eq!(set(text, "label", &["label:e".into()]), format!("{text} label:e"));
        assert_eq!(set(text, "milestone", &[]), text);
        assert_eq!(with_state(text, "closed"), text.replace("is:open", "state:closed"));
        // One that never closes is a character like any other, also inside a word.
        assert_eq!(terms("(a label:b").collect::<Vec<_>>(), ["(a", "label:b"]);
        assert_eq!(terms("a) f(x y)").collect::<Vec<_>>(), ["a)", "f(x", "y)"]);
        assert_eq!(terms("((a b) c").collect::<Vec<_>>(), ["((a", "b)", "c"]);
        assert_eq!(terms(&"(".repeat(50_000)).count(), 1);
    }

    #[test]
    fn what_is_added_counts_for_both_sides_of_an_or() {
        let text = "label:a OR label:b author:ada sort:updated-desc";
        assert_eq!(guarded(text), "(label:a OR label:b author:ada) sort:updated-desc");
        assert_eq!(guarded("(a OR b) c"), "(a OR b) c");
        assert_eq!(guarded("a or b AND c"), "a or b AND c");
        assert_eq!(with_state(text, "open"), "(label:a OR label:b author:ada) sort:updated-desc state:open");
        assert_eq!(with_state("is:open a OR is:open b", "closed"), "(a OR b) state:closed");
        assert_eq!(set("label:a OR label:b", "label", &["label:c".into()]), "label:c");
        assert_eq!(without_sort(text), "label:a OR label:b author:ada");
    }

    #[test]
    fn no_and_or_or_is_left_without_a_partner() {
        assert_eq!(set("label:a OR x", "label", &[]), "x");
        assert_eq!(set("x AND label:a AND y", "label", &[]), "x AND y");
        assert_eq!(set("x AND label:a", "label", &["label:b".into()]), "x AND label:b");
        assert_eq!(set("x OR label:a", "label", &["label:b".into()]), "x label:b");
        // Without a change the text stays as it was typed.
        assert_eq!(set("OR x", "label", &[]), "OR x");
        assert_eq!(split_kind("is:issue a OR is:issue b"), ("a OR b".into(), Some(false)));
        assert_eq!(split_kind("is:pr a OR is:issue b"), ("is:pr a OR is:issue b".into(), Some(true)));
    }

    #[test]
    fn active_is_a_state() {
        let text = with_state("state:open a", "active");
        assert_eq!((text.as_str(), state(&text)), ("(category:planned OR category:started) a", Some("active")));
        assert_eq!(with_state(&text, "closed"), "state:closed a");
        assert_eq!(state("( category:started  OR category:planned )"), Some("active"));
        assert_eq!(state("(category:planned OR label:x)"), None);
    }

    #[test]
    fn deeply_nested_brackets_in_has_words_do_not_overflow() {
        let deep = format!("{}crash{}", "(".repeat(20_000), ")".repeat(20_000));
        assert!(has_words(&deep));
        let empty = format!("{}{}", "(".repeat(20_000), ")".repeat(20_000));
        assert!(!has_words(&empty));
    }

    #[test]
    fn random_terms_never_panic_or_hang() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut state_rng = 0x2545_f491_4f6c_dd1d_u64;
            let mut next = || {
                state_rng ^= state_rng << 13;
                state_rng ^= state_rng >> 7;
                state_rng ^= state_rng << 17;
                state_rng
            };
            let pieces = [
                "is:open",
                "is:pr",
                "state:closed",
                "label:\"good first issue\"",
                "-label:x",
                "no:milestone",
                "sort:updated-desc",
                "repo:a/b",
                "AND",
                "OR",
                "NOT",
                "(",
                ")",
                "\"",
                "-",
                ":",
                " ",
                "\t",
                "\n",
                "category:planned",
                "category:started",
                "é",
                "ß",
                "🚀",
                "日本語",
                "\u{00a0}",
            ];
            let mut buf = String::new();
            for i in 0..300 {
                buf.clear();
                let count = (next() % 50) as usize + 1;
                for _ in 0..count {
                    buf.push_str(pieces[(next() as usize) % pieces.len()]);
                }
                if i % 60 == 0 {
                    buf.push_str(&"(".repeat(2_000));
                    buf.push_str("é");
                    buf.push_str(&")".repeat(2_000));
                }
                if i % 80 == 1 {
                    buf.push_str(&"label:é🚀 ".repeat(1_000));
                }
                let _: Vec<_> = terms(&buf).collect();
                let _ = values(&buf, "label");
                let _ = guarded(&buf);
                let _ = set(&buf, "label", &["label:x".into()]);
                let _ = state(&buf);
                let _ = with_state(&buf, "open");
                let _ = split_kind(&buf);
                let _ = has_words(&buf);
                for r in colored(&buf) {
                    let _ = &buf[r];
                }
            }
            let _ = tx.send(());
        });
        rx.recv_timeout(std::time::Duration::from_secs(4)).expect("terms random run timed out or panicked");
    }
}
