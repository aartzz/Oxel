use std::ops::Range;

/// Lower case, for comparing. Each letter keeps the length it has in lower case, so `marks` can count back.
pub fn fold(name: &str) -> String {
    let lower = name.to_lowercase();
    if lower.is_ascii() { lower } else { lower.replace('ß', "ss").replace('ς', "σ") }
}

pub struct Query(Vec<String>);

impl Query {
    pub fn new(text: &str) -> Self {
        Self(text.split_whitespace().map(fold).collect())
    }

    pub fn score(&self, lower: &str) -> Option<usize> {
        if self.0.is_empty() {
            return Some(0);
        }
        let mut score = 128usize.saturating_sub(lower.len());
        for word in &self.0 {
            score += locate(lower, word, None)?;
        }
        Some(score)
    }

    pub fn marks(&self, name: &str, lower: &str) -> Vec<Range<usize>> {
        let mut marks = vec![];
        for word in &self.0 {
            locate(lower, word, Some(&mut marks));
        }
        if marks.is_empty() {
            return marks;
        }
        // Map expanded lowercase characters back to whole source characters.
        if !name.is_ascii() {
            let mut pos = 0;
            let mut original = vec![];
            for (i, c) in name.char_indices() {
                let end = pos + c.to_lowercase().map(char::len_utf8).sum::<usize>();
                if marks.iter().any(|r| r.start < end && r.end > pos) {
                    original.push(i..i + c.len_utf8());
                }
                pos = end;
            }
            marks = original;
        }
        marks.sort_unstable_by_key(|r| r.start);
        let mut merged: Vec<Range<usize>> = vec![];
        for r in marks {
            if let Some(last) = merged.last_mut()
                && last.end >= r.start
            {
                last.end = last.end.max(r.end);
            } else {
                merged.push(r);
            }
        }
        merged
    }
}

fn locate(name: &str, word: &str, mut marks: Option<&mut Vec<Range<usize>>>) -> Option<usize> {
    let boundary = |i| !name[..i].ends_with(char::is_alphanumeric);
    if let Some(i) = name.find(word) {
        if let Some(marks) = marks {
            marks.push(i..i + word.len());
        }
        return Some(if boundary(i) { 1200 } else { 1000 });
    }
    // With gaps only from the start of a word, and close together. Any long title has all letters somewhere.
    let first = word.chars().next()?;
    let rest = &word[first.len_utf8()..];
    for (from, _) in name.match_indices(first).filter(|&(i, _)| boundary(i)) {
        // Ranking needs only the score. Collect offsets only for rows that will be drawn.
        let mut pos = from + first.len_utf8();
        let before = marks.as_ref().map_or(0, |m| m.len());
        if let Some(m) = &mut marks {
            m.push(from..pos);
        }
        let all = rest.chars().all(|c| {
            let Some(i) = name[pos..].find(c).map(|i| pos + i) else { return false };
            pos = i + c.len_utf8();
            if let Some(m) = &mut marks {
                m.push(i..pos);
            }
            true
        });
        if all && pos - from <= word.len() * 4 + 4 {
            return Some(600);
        }
        if let Some(m) = &mut marks {
            m.truncate(before);
        }
        if !all {
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_gaps() {
        let q = Query::new("rs srC");
        assert!(q.score("src/lib.rs").is_some());
        assert!(q.score("src/lib").is_none());
        let q = Query::new("ab");
        assert!(q.score("cab") > q.score("a b"));
        assert_eq!(q.marks("a b", "a b"), [0..1, 2..3]);
        assert!(q.marks("a", "a").is_empty());
        assert!(q.score("ca b").is_none(), "gaps count only from the start of a word");
        assert!(q.score("all of these letters are far from b").is_none());
        assert!(q.score("another word, a b").is_some(), "a later start may be close enough");
    }

    #[test]
    fn rejected_starts_leave_no_marks() {
        let name = "a very long stretch then a b";
        let at = name.rfind("a b").unwrap();
        assert_eq!(Query::new("ab ax").marks(name, name), [at..at + 1, at + 2..at + 3]);
        assert_eq!(Query::new("éx").marks("é x", "é x"), [0..2, 3..4]);
    }

    #[test]
    fn source_offsets() {
        let name = "İstanbul Straße";
        let q = Query::new("SSE i BUL");
        let lower = fold(name);
        assert!(q.score(&lower).is_some());
        let pieces: Vec<_> = q.marks(name, &lower).into_iter().map(|r| &name[r]).collect();
        assert_eq!(pieces, ["İ", "bul", "ße"]);
    }
}
