//! What a repository says about its files by their paths: who owns them, and which ones nobody writes by hand.

/// A `CODEOWNERS` file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Owners {
    rules: Vec<OwnerRule>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct OwnerRule {
    pattern: Pattern,
    owners: Vec<String>,
}

impl Owners {
    pub fn parse(text: &str) -> Self {
        let mut rules = Vec::new();
        for line in text.lines() {
            if let Some(rule) = parse_owner_line(line) {
                rules.push(rule);
            }
        }
        Self { rules }
    }

    /// Who owns a file: logins and teams with `@`, or email addresses. The last matching line counts, and a line without owners means nobody.
    pub fn of(&self, path: &str) -> &[String] {
        let segments = split_path(path);
        if segments.is_empty() {
            return &[];
        }
        for rule in self.rules.iter().rev() {
            if rule.pattern.matches(&segments) {
                return &rule.owners;
            }
        }
        &[]
    }
}

/// The lines of a `.gitattributes` file about `linguist-generated` and `linguist-vendored`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Attributes {
    rules: Vec<AttrRule>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AttrRule {
    pattern: Pattern,
    generated: Option<bool>,
    vendored: Option<bool>,
}

impl Attributes {
    pub fn parse(text: &str) -> Self {
        let mut rules = Vec::new();
        for line in text.lines() {
            if let Some(rule) = parse_attr_line(line) {
                rules.push(rule);
            }
        }
        Self { rules }
    }
}

/// Why a file starts closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dull {
    Generated,
    Lock,
    Vendored,
}

/// What `.gitattributes` says wins, also when it says no (`-linguist-generated`, `linguist-generated=false`, `!linguist-generated`). Otherwise names decide.
pub fn dull(path: &str, attributes: &Attributes) -> Option<Dull> {
    let segments = split_path(path);
    let &name = segments.last()?;

    let mut generated = None;
    let mut vendored = None;
    for rule in attributes.rules.iter().rev() {
        let need_gen = generated.is_none() && rule.generated.is_some();
        let need_ven = vendored.is_none() && rule.vendored.is_some();
        if (need_gen || need_ven) && rule.pattern.matches(&segments) {
            if generated.is_none() {
                generated = rule.generated;
            }
            if vendored.is_none() {
                vendored = rule.vendored;
            }
            if generated.is_some() && vendored.is_some() {
                break;
            }
        }
    }

    if generated == Some(true) {
        return Some(Dull::Generated);
    }
    if vendored == Some(true) {
        return Some(Dull::Vendored);
    }
    // `.gitattributes` has no separate lock attribute, so an explicit no on
    // `linguist-generated` also overrides lock-file and generated-name defaults.
    if generated != Some(false) {
        if is_lock_file(name) {
            return Some(Dull::Lock);
        }
        if is_generated_name(name) {
            return Some(Dull::Generated);
        }
    }
    if vendored != Some(false) && is_vendored_path(&segments) {
        return Some(Dull::Vendored);
    }
    None
}

fn split_path(path: &str) -> Vec<&str> {
    path.split('/').filter(|s| !s.is_empty()).collect()
}

fn is_lock_file(name: &str) -> bool {
    matches!(
        name,
        "Cargo.lock"
            | "package-lock.json"
            | "npm-shrinkwrap.json"
            | "yarn.lock"
            | "pnpm-lock.yaml"
            | "bun.lock"
            | "bun.lockb"
            | "Gemfile.lock"
            | "composer.lock"
            | "poetry.lock"
            | "uv.lock"
            | "Pipfile.lock"
            | "pdm.lock"
            | "go.sum"
            | "flake.lock"
            | "deno.lock"
            | "mix.lock"
            | "Podfile.lock"
            | "Package.resolved"
            | "packages.lock.json"
            | "gradle.lockfile"
            | "pubspec.lock"
    )
}

fn is_generated_name(name: &str) -> bool {
    const SUFFIXES: &[&str] = &[
        ".min.js",
        ".min.css",
        ".js.map",
        ".css.map",
        ".pb.go",
        "_pb2.py",
        ".pb.h",
        ".pb.cc",
        ".g.dart",
        ".designer.cs",
    ];
    let bytes = name.as_bytes();
    SUFFIXES.iter().any(|suffix| {
        let sb = suffix.as_bytes();
        bytes.len() >= sb.len() && bytes[bytes.len() - sb.len()..].eq_ignore_ascii_case(sb)
    })
}

fn is_vendored_path(segments: &[&str]) -> bool {
    // Only parent folders count, not the file name itself.
    let parents = &segments[..segments.len().saturating_sub(1)];
    parents.iter().any(|&seg| {
        matches!(
            seg,
            "node_modules"
                | "vendor"
                | "third_party"
                | "third-party"
                | "bower_components"
                | "Godeps"
                | "Carthage"
                | "Pods"
        )
    })
}

// --- Pattern representation and matching ---

#[derive(Debug, Clone, PartialEq, Eq)]
struct Pattern {
    segments: Vec<Segment>,
    /// True when the pattern also matches everything below a matched path
    /// (CODEOWNERS folder names without a trailing slash, like `docs`).
    match_below: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Segment {
    DoubleStar,
    Match(Vec<Atom>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Atom {
    Literal(char),
    AnyChar,
    AnySeq,
    Class { negated: bool, items: Vec<ClassItem> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ClassItem {
    Single(char),
    Range(char, char),
}

impl Pattern {
    fn matches(&self, path: &[&str]) -> bool {
        if self.segments.is_empty() || path.is_empty() {
            return false;
        }
        if match_segments(&self.segments, path) {
            return true;
        }
        if self.match_below {
            // Check whether any strict prefix of `path` matches as the folder.
            for len in 1..path.len() {
                if match_segments(&self.segments, &path[..len]) {
                    return true;
                }
            }
        }
        false
    }
}

/// Segment-level two-pointer matcher: polynomial even on `**/a/**/a/**/b`.
fn match_segments(pattern: &[Segment], path: &[&str]) -> bool {
    let mut pi = 0;
    let mut si = 0;
    let mut star_pi: Option<usize> = None;
    let mut star_si = 0;

    while si < path.len() {
        if pi < pattern.len() {
            match &pattern[pi] {
                Segment::DoubleStar => {
                    star_pi = Some(pi + 1);
                    star_si = si;
                    pi += 1;
                    continue;
                }
                Segment::Match(atoms) => {
                    if match_atoms(atoms, path[si]) {
                        pi += 1;
                        si += 1;
                        continue;
                    }
                }
            }
        }
        if let Some(sp) = star_pi {
            star_si += 1;
            si = star_si;
            pi = sp;
        } else {
            return false;
        }
    }

    while pi < pattern.len() && matches!(pattern[pi], Segment::DoubleStar) {
        pi += 1;
    }
    pi == pattern.len()
}

/// Character-level two-pointer matcher for one path segment.
fn match_atoms(atoms: &[Atom], text: &str) -> bool {
    let mut ai = 0;
    let mut ti = 0;
    let mut star_ai: Option<usize> = None;
    let mut star_ti = 0;

    while ti < text.len() {
        if ai < atoms.len() {
            if matches!(atoms[ai], Atom::AnySeq) {
                star_ai = Some(ai + 1);
                star_ti = ti;
                ai += 1;
                continue;
            }
            if let Some(ch) = text[ti..].chars().next()
                && atom_matches(&atoms[ai], ch)
            {
                ai += 1;
                ti += ch.len_utf8();
                continue;
            }
        }
        if let Some(sa) = star_ai {
            let Some(ch) = text[star_ti..].chars().next() else {
                return false;
            };
            star_ti += ch.len_utf8();
            ti = star_ti;
            ai = sa;
        } else {
            return false;
        }
    }

    while ai < atoms.len() && matches!(atoms[ai], Atom::AnySeq) {
        ai += 1;
    }
    ai == atoms.len()
}

fn atom_matches(atom: &Atom, ch: char) -> bool {
    match atom {
        Atom::Literal(c) => *c == ch,
        Atom::AnyChar => true,
        Atom::AnySeq => true,
        Atom::Class { negated, items } => {
            let hit = items.iter().any(|item| match *item {
                ClassItem::Single(c) => c == ch,
                ClassItem::Range(lo, hi) => ch >= lo && ch <= hi,
            });
            if *negated { !hit } else { hit }
        }
    }
}

// --- CODEOWNERS parser ---

fn parse_owner_line(line: &str) -> Option<OwnerRule> {
    let trimmed = line.trim_start_matches([' ', '\t']);
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }

    let (raw_pattern, rest) = split_codeowners_pattern(trimmed);
    if raw_pattern.is_empty() {
        return None;
    }
    // `!` and `[ ]` are unsupported in GitHub CODEOWNERS; skip the whole line.
    if raw_pattern.contains(['!', '[', ']']) {
        return None;
    }

    let pattern = compile_codeowners_pattern(raw_pattern)?;

    // Strip any inline `#` comment after the pattern/owners.
    let owners_part = match rest.find('#') {
        Some(idx) => &rest[..idx],
        None => rest,
    };
    let owners = owners_part.split_ascii_whitespace().map(String::from).collect();

    Some(OwnerRule { pattern, owners })
}

/// Splits the first token of a CODEOWNERS line, keeping `\ ` inside the pattern.
fn split_codeowners_pattern(line: &str) -> (&str, &str) {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if i + 1 < bytes.len() => i += 2,
            b' ' | b'\t' => return (&line[..i], &line[i..]),
            _ => i += 1,
        }
    }
    (line, "")
}

fn compile_codeowners_pattern(raw: &str) -> Option<Pattern> {
    let trailing_slash = raw.ends_with('/');
    let without_trailing = raw.trim_end_matches('/');
    if without_trailing.is_empty() {
        return None;
    }

    let anchored = without_trailing.contains('/');
    let body = without_trailing.trim_start_matches('/');
    if body.is_empty() {
        return None;
    }

    let mut segments = Vec::new();
    let mut last_is_literal = false;

    for raw_seg in body.split('/') {
        if raw_seg.is_empty() {
            continue;
        }
        if raw_seg == "**" {
            if !matches!(segments.last(), Some(Segment::DoubleStar)) {
                segments.push(Segment::DoubleStar);
            }
            last_is_literal = false;
        } else {
            let (atoms, has_wild) = parse_segment_atoms(raw_seg, false);
            segments.push(Segment::Match(atoms));
            last_is_literal = !has_wild;
        }
    }
    if segments.is_empty() {
        return None;
    }

    // Unanchored patterns match at any depth.
    if !anchored && !matches!(segments.first(), Some(Segment::DoubleStar)) {
        segments.insert(0, Segment::DoubleStar);
    }

    // Trailing `/` or trailing `/**` after another segment matches strictly below that directory.
    let ends_with_double_star = segments.len() > 1 && matches!(segments.last(), Some(Segment::DoubleStar));
    if trailing_slash {
        if !matches!(segments.last(), Some(Segment::DoubleStar)) {
            segments.push(Segment::Match(vec![Atom::AnySeq]));
            segments.push(Segment::DoubleStar);
        } else if ends_with_double_star {
            let last = segments.len() - 1;
            segments.insert(last, Segment::Match(vec![Atom::AnySeq]));
        }
        return Some(Pattern { segments, match_below: false });
    }
    if ends_with_double_star {
        let last = segments.len() - 1;
        segments.insert(last, Segment::Match(vec![Atom::AnySeq]));
        return Some(Pattern { segments, match_below: false });
    }

    // A literal final segment (e.g. `docs`, `/docs`, `a/docs`) may name a folder,
    // so it matches both the path itself and everything below it; `docs/*` does not.
    Some(Pattern { segments, match_below: last_is_literal })
}

// --- `.gitattributes` parser ---

fn parse_attr_line(line: &str) -> Option<AttrRule> {
    let trimmed = line.trim_start_matches([' ', '\t']);
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }

    let (raw_pattern, rest, quoted) = split_attr_pattern(trimmed)?;
    if raw_pattern.is_empty() {
        return None;
    }
    // Negative patterns are forbidden in `.gitattributes`.
    if !quoted && raw_pattern.starts_with('!') {
        return None;
    }

    let mut generated = None;
    let mut vendored = None;
    for token in rest.split_ascii_whitespace() {
        if let Some(val) = parse_bool_attr(token, "linguist-generated") {
            generated = Some(val);
        } else if let Some(val) = parse_bool_attr(token, "linguist-vendored") {
            vendored = Some(val);
        }
    }
    if generated.is_none() && vendored.is_none() {
        return None;
    }

    let pattern = compile_attr_pattern(&raw_pattern)?;
    Some(AttrRule { pattern, generated, vendored })
}

/// Parses one attribute token for `name` (set, `-name`, `!name`, `name=true`, `name=false`).
fn parse_bool_attr(token: &str, name: &str) -> Option<bool> {
    if token == name {
        return Some(true);
    }
    if let Some(rest) = token.strip_prefix('-') {
        return (rest == name).then_some(false);
    }
    if let Some(rest) = token.strip_prefix('!') {
        return (rest == name).then_some(false);
    }
    if let Some(rest) = token.strip_prefix(name)
        && let Some(val) = rest.strip_prefix('=')
    {
        return match val {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        };
    }
    None
}

/// Extracts the pattern (quoted or unquoted) and the remaining attributes slice.
fn split_attr_pattern(line: &str) -> Option<(String, &str, bool)> {
    if let Some(after_quote) = line.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = after_quote.char_indices();
        while let Some((idx, ch)) = chars.next() {
            match ch {
                '\\' => {
                    let (_, escaped) = chars.next()?;
                    match escaped {
                        // Preserve glob-escaping backslashes for the glob compiler.
                        '*' | '?' | '[' | ']' | '\\' => {
                            out.push('\\');
                            out.push(escaped);
                        }
                        't' => out.push('\t'),
                        _ => out.push(escaped),
                    }
                }
                '"' => {
                    let rest = &after_quote[idx + 1..];
                    return Some((out, rest, true));
                }
                _ => out.push(ch),
            }
        }
        // Unclosed quote.
        return None;
    }

    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if i + 1 < bytes.len() => i += 2,
            b' ' | b'\t' => return Some((line[..i].to_string(), &line[i..], false)),
            _ => i += 1,
        }
    }
    Some((line.to_string(), "", false))
}

fn compile_attr_pattern(raw: &str) -> Option<Pattern> {
    // Trailing `/` never matches a file in `.gitattributes` (needs `docs/**`).
    if raw.ends_with('/') {
        return None;
    }

    let has_slash = raw.contains('/');
    let body = raw.trim_start_matches('/');
    if body.is_empty() {
        return None;
    }

    let mut segments = Vec::new();
    for raw_seg in body.split('/') {
        if raw_seg.is_empty() {
            continue;
        }
        if raw_seg == "**" {
            if !matches!(segments.last(), Some(Segment::DoubleStar)) {
                segments.push(Segment::DoubleStar);
            }
        } else {
            let (atoms, _) = parse_segment_atoms(raw_seg, true);
            segments.push(Segment::Match(atoms));
        }
    }
    if segments.is_empty() {
        return None;
    }

    // Without a slash, the pattern matches the file name at any depth.
    if !has_slash && !matches!(segments.first(), Some(Segment::DoubleStar)) {
        segments.insert(0, Segment::DoubleStar);
    }

    // `docs/**` matches everything strictly below `docs`, not a file named `docs`.
    if segments.len() > 1 && matches!(segments.last(), Some(Segment::DoubleStar)) {
        let last = segments.len() - 1;
        segments.insert(last, Segment::Match(vec![Atom::AnySeq]));
    }

    Some(Pattern { segments, match_below: false })
}

/// Parses one segment's glob atoms. Returns `(atoms, has_wildcard)`.
fn parse_segment_atoms(seg: &str, allow_classes: bool) -> (Vec<Atom>, bool) {
    let chars: Vec<char> = seg.chars().collect();
    let mut atoms = Vec::with_capacity(chars.len());
    let mut has_wild = false;
    let mut i = 0;

    while i < chars.len() {
        match chars[i] {
            '\\' => {
                if i + 1 < chars.len() {
                    atoms.push(Atom::Literal(chars[i + 1]));
                    i += 2;
                } else {
                    atoms.push(Atom::Literal('\\'));
                    i += 1;
                }
            }
            '*' => {
                has_wild = true;
                if !matches!(atoms.last(), Some(Atom::AnySeq)) {
                    atoms.push(Atom::AnySeq);
                }
                i += 1;
            }
            '?' => {
                has_wild = true;
                atoms.push(Atom::AnyChar);
                i += 1;
            }
            '[' if allow_classes => {
                if let Some((class_atom, next_i)) = parse_char_class(&chars, i) {
                    has_wild = true;
                    atoms.push(class_atom);
                    i = next_i;
                } else {
                    atoms.push(Atom::Literal('['));
                    i += 1;
                }
            }
            ch => {
                atoms.push(Atom::Literal(ch));
                i += 1;
            }
        }
    }

    (atoms, has_wild)
}

/// Parses `[abc]`, `[a-z]`, `[!a-z]`, `[^a-z]` starting at `chars[start] == '['`.
/// Returns `None` if there is no closing `]`.
fn parse_char_class(chars: &[char], start: usize) -> Option<(Atom, usize)> {
    let mut i = start + 1;
    if i >= chars.len() {
        return None;
    }
    let negated = if chars[i] == '!' || chars[i] == '^' {
        i += 1;
        true
    } else {
        false
    };

    let mut items = Vec::new();
    let first_idx = i;
    while i < chars.len() {
        // A `]` right at the start of the class is a literal character, not the closer.
        if chars[i] == ']' && i > first_idx {
            return Some((Atom::Class { negated, items }, i + 1));
        }
        let ch = if chars[i] == '\\' && i + 1 < chars.len() {
            i += 1;
            chars[i]
        } else {
            chars[i]
        };
        i += 1;

        if i + 1 < chars.len() && chars[i] == '-' && chars[i + 1] != ']' {
            i += 1; // skip '-'
            let hi = if chars[i] == '\\' && i + 1 < chars.len() {
                i += 1;
                chars[i]
            } else {
                chars[i]
            };
            i += 1;
            items.push(ClassItem::Range(ch, hi));
        } else {
            items.push(ClassItem::Single(ch));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codeowners_patterns() {
        let cases: &[(&str, &str, bool)] = &[
            // Wildcards and depth
            ("*", "a.rs", true),
            ("*", "dir/sub/a.rs", true),
            ("*.js", "app.js", true),
            ("*.js", "src/app.js", true),
            ("*.js", "src/app.JS", false),
            ("/*.js", "app.js", true),
            ("/*.js", "src/app.js", false),
            ("/*", "root.txt", true),
            ("/*", "sub/root.txt", false),
            ("a?b.rs", "axb.rs", true),
            ("a?b.rs", "aéb.rs", true),
            ("a?b.rs", "ab.rs", false),
            ("a?b.rs", "axxb.rs", false),
            // Folders vs `docs/*`
            ("docs/", "docs/a.md", true),
            ("docs/", "docs/sub/a.md", true),
            ("docs/", "pkg/docs/a.md", true),
            ("docs/", "docs", false),
            ("/docs/", "docs/a.md", true),
            ("/docs/", "docs/sub/a.md", true),
            ("/docs/", "pkg/docs/a.md", false),
            ("docs", "docs", true),
            ("docs", "docs/a.md", true),
            ("docs", "docs/sub/a.md", true),
            ("docs", "pkg/docs/a.md", true),
            ("docs", "docs2/a.md", false),
            ("/docs", "docs/a.md", true),
            ("/docs", "pkg/docs/a.md", false),
            ("docs/*", "docs/a.md", true),
            ("docs/*", "docs/sub/a.md", false),
            ("docs/*", "pkg/docs/a.md", false),
            ("docs/**", "docs/a.md", true),
            ("docs/**", "docs/sub/a.md", true),
            ("docs/**", "docs", false),
            // Double star
            ("**/logs", "logs", true),
            ("**/logs", "a/logs/err.txt", true),
            ("**/logs/", "a/logs/err.txt", true),
            ("**/logs/", "a/logs", false),
            ("a/**/b", "a/b", true),
            ("a/**/b", "a/x/y/b", true),
            ("a/**/b", "a/x/b/c.txt", true),
            ("a/**/b", "z/a/b", false),
            // Escapes
            (r"my\ folder/a.txt", "my folder/a.txt", true),
            (r"my\ folder/a.txt", "my_folder/a.txt", false),
            (r"\#notes.md", "#notes.md", true),
            (r"\#notes.md", "dir/#notes.md", true),
        ];

        for &(pattern, path, expected) in cases {
            let owners = Owners::parse(&format!("{pattern} @alice"));
            let matched = owners.of(path) == ["@alice"];
            assert_eq!(matched, expected, "pattern={pattern:?} path={path:?}");
        }
    }

    #[test]
    fn codeowners_precedence_and_skipped_lines() {
        let text = "\
# whole line comment
   # indented comment

* @default @team/core
*.rs @rust-team # inline comment
docs/ @docs-team alice@example.com
docs/public/ # unowned override
!ignored.rs @nobody
[a-z].rs @nobody
";
        let owners = Owners::parse(text);
        assert_eq!(owners.of("README.md"), &["@default", "@team/core"]);
        assert_eq!(owners.of("src/lib.rs"), &["@rust-team"]);
        assert_eq!(owners.of("docs/guide.md"), &["@docs-team", "alice@example.com"]);
        assert!(owners.of("docs/public/index.html").is_empty());
        // Skipped `!` and `[a-z]` lines do not override `*.rs`.
        assert_eq!(owners.of("ignored.rs"), &["@rust-team"]);
        assert_eq!(owners.of("a.rs"), &["@rust-team"]);
    }

    #[test]
    fn gitattributes_patterns() {
        let cases: &[(&str, &str, bool)] = &[
            ("*.snap", "a.snap", true),
            ("*.snap", "tests/a.snap", true),
            ("/*.snap", "a.snap", true),
            ("/*.snap", "tests/a.snap", false),
            ("docs", "docs", true),
            ("docs", "a/docs", true),
            ("docs", "docs/a.md", false),
            ("docs/", "docs/a.md", false),
            ("docs/**", "docs/a.md", true),
            ("docs/**", "docs/sub/a.md", true),
            ("docs/**", "docs", false),
            ("**/gen/**", "gen/a.rs", true),
            ("**/gen/**", "pkg/gen/sub/a.rs", true),
            ("file[0-9].txt", "file7.txt", true),
            ("file[0-9].txt", "dir/file0.txt", true),
            ("file[0-9].txt", "filea.txt", false),
            ("file[abc].txt", "fileb.txt", true),
            ("file[abc].txt", "filed.txt", false),
            ("file[!0-9].txt", "filea.txt", true),
            ("file[!0-9].txt", "file3.txt", false),
            (r#""a b.txt""#, "a b.txt", true),
            (r#""a b.txt""#, "dir/a b.txt", true),
            (r#""dir/a b.txt""#, "dir/a b.txt", true),
            (r#""dir/a b.txt""#, "x/dir/a b.txt", false),
        ];

        for &(pattern, path, expected) in cases {
            let attrs = Attributes::parse(&format!("{pattern} binary linguist-generated"));
            let matched = dull(path, &attrs) == Some(Dull::Generated);
            assert_eq!(matched, expected, "pattern={pattern:?} path={path:?}");
        }
    }

    #[test]
    fn gitattributes_overrides_and_independence() {
        let attrs = Attributes::parse(
            "\
# comment
*.js binary linguist-generated
src/keep.js -linguist-generated
src/keep2.js linguist-generated=false
src/keep3.js !linguist-generated
vendor/** -linguist-vendored
third/lib/** linguist-vendored=true
Cargo.lock -linguist-generated
custom.min.js -linguist-generated
",
        );

        let cases: &[(&str, Option<Dull>)] = &[
            ("dist/app.js", Some(Dull::Generated)),
            ("src/keep.js", None),
            ("src/keep2.js", None),
            ("src/keep3.js", None),
            ("vendor/foo.go", None),
            // `-linguist-vendored` does not cancel `*.min.js`.
            ("vendor/app.min.js", Some(Dull::Generated)),
            ("third/lib/x.c", Some(Dull::Vendored)),
            ("Cargo.lock", None),
            ("custom.min.js", None),
        ];

        for &(path, expected) in cases {
            assert_eq!(dull(path, &attrs), expected, "path={path:?}");
        }
    }

    #[test]
    fn dull_by_name() {
        let empty = Attributes::default();
        let cases: &[(&str, Option<Dull>)] = &[
            // Lock files
            ("Cargo.lock", Some(Dull::Lock)),
            ("a/b/package-lock.json", Some(Dull::Lock)),
            ("npm-shrinkwrap.json", Some(Dull::Lock)),
            ("yarn.lock", Some(Dull::Lock)),
            ("pnpm-lock.yaml", Some(Dull::Lock)),
            ("bun.lock", Some(Dull::Lock)),
            ("bun.lockb", Some(Dull::Lock)),
            ("Gemfile.lock", Some(Dull::Lock)),
            ("composer.lock", Some(Dull::Lock)),
            ("poetry.lock", Some(Dull::Lock)),
            ("uv.lock", Some(Dull::Lock)),
            ("Pipfile.lock", Some(Dull::Lock)),
            ("pdm.lock", Some(Dull::Lock)),
            ("go.sum", Some(Dull::Lock)),
            ("flake.lock", Some(Dull::Lock)),
            ("deno.lock", Some(Dull::Lock)),
            ("mix.lock", Some(Dull::Lock)),
            ("Podfile.lock", Some(Dull::Lock)),
            ("Package.resolved", Some(Dull::Lock)),
            ("packages.lock.json", Some(Dull::Lock)),
            ("gradle.lockfile", Some(Dull::Lock)),
            ("pubspec.lock", Some(Dull::Lock)),
            // Generated names (case-insensitive)
            ("dist/app.min.js", Some(Dull::Generated)),
            ("dist/APP.MIN.CSS", Some(Dull::Generated)),
            ("dist/app.js.map", Some(Dull::Generated)),
            ("dist/app.css.map", Some(Dull::Generated)),
            ("api/user.pb.go", Some(Dull::Generated)),
            ("api/user_pb2.py", Some(Dull::Generated)),
            ("api/user.pb.h", Some(Dull::Generated)),
            ("api/user.pb.cc", Some(Dull::Generated)),
            ("lib/model.g.dart", Some(Dull::Generated)),
            ("ui/Form1.Designer.cs", Some(Dull::Generated)),
            // Vendored folders
            ("node_modules/pkg/index.js", Some(Dull::Vendored)),
            ("a/vendor/lib.go", Some(Dull::Vendored)),
            ("third_party/zlib/crc.c", Some(Dull::Vendored)),
            ("third-party/foo/bar.c", Some(Dull::Vendored)),
            ("bower_components/jquery/jquery.js", Some(Dull::Vendored)),
            ("Godeps/Godeps.json", Some(Dull::Vendored)),
            ("Carthage/Build/Foo.swift", Some(Dull::Vendored)),
            ("Pods/AFNetworking/AF.m", Some(Dull::Vendored)),
            // Normal files
            ("src/main.rs", None),
            ("docs/vendor", None),
            ("notes.txt", None),
        ];

        for &(path, expected) in cases {
            assert_eq!(dull(path, &empty), expected, "path={path:?}");
        }
    }

    #[test]
    fn no_backtracking_blowup() {
        let deep_pattern = "**/a/**/a/**/a/**/a/**/a/**/a/**/a/**/a/**/b";
        let owners = Owners::parse(&format!("{deep_pattern} @alice"));
        let miss = format!("{}c", "a/".repeat(40));
        let hit = format!("{}b", "a/".repeat(40));
        assert!(owners.of(&miss).is_empty());
        assert_eq!(owners.of(&hit), &["@alice"]);

        let many_stars = "a*a*a*a*a*a*a*a*a*a*a*b";
        let attrs = Attributes::parse(&format!("{many_stars} linguist-generated"));
        let seg_miss = format!("{}c", "a".repeat(80));
        let seg_hit = format!("{}b", "a".repeat(80));
        assert_eq!(dull(&seg_miss, &attrs), None);
        assert_eq!(dull(&seg_hit, &attrs), Some(Dull::Generated));
    }

    #[test]
    fn never_panics_on_weird_input() {
        let garbage = [
            "",
            "/",
            "///",
            "\\",
            "\"unclosed",
            "\"trailing\\",
            "[unclosed @a",
            "[z-a] linguist-generated",
            "[] linguist-generated",
            "[!] linguist-generated",
            "café/naïve/🦀.rs @alice",
            "日本語/*.rs linguist-generated",
        ];
        for g in garbage {
            let owners = Owners::parse(g);
            let _ = owners.of(g);
            let _ = owners.of("café/🦀.rs");
            let attrs = Attributes::parse(g);
            let _ = dull(g, &attrs);
            let _ = dull("café/🦀.rs", &attrs);
        }
    }
}
