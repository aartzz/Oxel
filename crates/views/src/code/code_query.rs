//! What is typed into the code search, with the same words as on github.com.

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct CodeQuery {
    /// An exact piece of text, or a regular expression.
    pub text: String,
    pub regex: bool,
    pub paths: Vec<String>,
    pub without: Vec<String>,
    pub languages: Vec<String>,
    pub without_languages: Vec<String>,
    /// Has a word that only GitHub understands, such as `org:`.
    pub only_github: bool,
}

const ONLY_GITHUB: &[&str] =
    &["repo", "org", "user", "symbol", "content", "is", "in", "filename", "extension", "size", "fork"];

/// Names as on GitHub, and the files that belong to them.
const LANGUAGES: &[(&[&str], &[&str])] = &[
    (&["rust", "rs"], &["*.rs"]),
    (&["typescript", "ts"], &["*.ts", "*.mts", "*.cts"]),
    (&["tsx"], &["*.tsx"]),
    (&["javascript", "js"], &["*.js", "*.jsx", "*.mjs", "*.cjs"]),
    (&["python", "py"], &["*.py", "*.pyi"]),
    (&["go", "golang"], &["*.go"]),
    (&["c"], &["*.c", "*.h"]),
    (&["c++", "cpp"], &["*.cc", "*.cpp", "*.cxx", "*.hpp", "*.hh", "*.hxx", "*.h"]),
    (&["c#", "csharp", "cs"], &["*.cs"]),
    (&["objective-c", "objc"], &["*.m", "*.h"]),
    (&["objective-c++", "objc++"], &["*.mm"]),
    (&["java"], &["*.java"]),
    (&["kotlin"], &["*.kt", "*.kts"]),
    (&["swift"], &["*.swift"]),
    (&["ruby", "rb"], &["*.rb", "*.gemspec", "*Gemfile", "*Rakefile", "*Podfile"]),
    (&["php"], &["*.php"]),
    (&["scala"], &["*.scala", "*.sbt"]),
    (&["elixir"], &["*.ex", "*.exs"]),
    (&["erlang"], &["*.erl", "*.hrl"]),
    (&["haskell"], &["*.hs"]),
    (&["ocaml"], &["*.ml", "*.mli"]),
    (&["clojure"], &["*.clj", "*.cljs", "*.cljc"]),
    (&["lua"], &["*.lua"]),
    (&["perl"], &["*.pl", "*.pm"]),
    (&["r"], &["*.r", "*.R"]),
    (&["julia"], &["*.jl"]),
    (&["dart"], &["*.dart"]),
    (&["zig"], &["*.zig"]),
    (&["nix"], &["*.nix"]),
    (&["shell", "sh", "bash", "zsh"], &["*.sh", "*.bash", "*.zsh"]),
    (&["powershell"], &["*.ps1", "*.psm1"]),
    (&["sql"], &["*.sql"]),
    (&["html"], &["*.html", "*.htm"]),
    (&["vue"], &["*.vue"]),
    (&["svelte"], &["*.svelte"]),
    (&["css"], &["*.css"]),
    (&["scss"], &["*.scss"]),
    (&["json"], &["*.json", "*.jsonc"]),
    (&["yaml", "yml"], &["*.yml", "*.yaml"]),
    (&["toml"], &["*.toml", "*Cargo.lock"]),
    (&["xml"], &["*.xml", "*.plist"]),
    (&["markdown", "md"], &["*.md", "*.mdx", "*.markdown"]),
    (&["graphql"], &["*.graphql", "*.gql"]),
    (&["protobuf", "proto", "protocol-buffer"], &["*.proto"]),
    (&["makefile", "make"], &["*Makefile", "*.mk"]),
    (&["cmake"], &["*.cmake", "*CMakeLists.txt"]),
    (&["dockerfile"], &["*Dockerfile", "*.dockerfile"]),
    (&["hcl", "terraform"], &["*.tf", "*.hcl"]),
    (&["metal"], &["*.metal"]),
];

fn patterns(languages: &[String]) -> Vec<String> {
    let known = |name: &str| LANGUAGES.iter().find(|(names, _)| names.contains(&name)).map(|(_, files)| *files);
    let files = |name: &String| match known(name) {
        Some(files) => files.iter().map(|file| file.to_string()).collect(),
        None => vec![format!("*.{name}")],
    };
    languages.iter().flat_map(files).collect()
}

/// The typed words with the place of each, where quotes and `/…/` keep spaces together.
fn words(typed: &str) -> Vec<std::ops::Range<usize>> {
    let mut words = vec![];
    let mut start = None;
    let mut inside = None;
    let mut escaped = false;
    for (at, c) in typed.char_indices() {
        if start.is_none() && !c.is_whitespace() {
            start = Some(at);
            // A slash later in a word is part of a path.
            inside = (c == '/' && typed[at + 1..].contains('/')).then_some('/');
            if inside.is_some() {
                continue;
            }
        }
        match inside {
            Some(_) if escaped => escaped = false,
            Some(_) if c == '\\' => escaped = true,
            Some(end) if c == end => inside = None,
            Some(_) => {}
            None if c == '"' && typed[at + 1..].contains('"') => inside = Some('"'),
            None if c.is_whitespace() => words.extend(start.take().map(|from| from..at)),
            None => {}
        }
    }
    words.extend(start.map(|from| from..typed.len()));
    words
}

impl CodeQuery {
    pub fn parse(typed: &str) -> Self {
        let mut this = Self::default();
        let mut text = String::new();
        let mut end = 0;
        let mut not = None;
        for word in words(typed) {
            let gap = &typed[end..word.start];
            end = word.end;
            let shown = &typed[word];
            if this.qualifier(shown, not.is_some()) {
                not = None;
                continue;
            }
            if let Some(not) = not.take() {
                text.push_str(not);
            }
            if shown == "NOT" {
                not = Some(" NOT");
                continue;
            }
            if !text.is_empty() {
                text.push_str(gap);
            }
            text.push_str(shown);
        }
        if let Some(not) = not {
            text.push_str(not);
        }
        let text = text.trim();
        let between = |mark: char| {
            let inner = text.strip_prefix(mark)?.strip_suffix(mark)?;
            let ends_there = !inner.replace(&format!("\\{mark}"), "").contains(mark);
            (!inner.is_empty() && ends_there).then(|| inner.replace(&format!("\\{mark}"), &mark.to_string()))
        };
        (this.text, this.regex) = match (between('"'), between('/')) {
            (Some(quoted), _) => (quoted, false),
            (_, Some(regex)) => (regex, true),
            _ => (text.to_string(), false),
        };
        this
    }

    /// Takes a word such as `path:src`. False if it's something to search for.
    fn qualifier(&mut self, word: &str, not: bool) -> bool {
        let (word, not) = word.strip_prefix('-').map_or((word, not), |word| (word, true));
        let Some((name, value)) = word.split_once(':') else { return false };
        let value = value.trim_matches('"');
        // `std::fs` and `is:` are text.
        if value.is_empty() || value.starts_with(':') {
            return false;
        }
        match (name.to_ascii_lowercase().as_str(), not) {
            ("path", false) => self.paths.push(value.into()),
            ("path", true) => self.without.push(value.into()),
            ("language" | "lang", false) => self.languages.push(value.to_lowercase()),
            ("language" | "lang", true) => self.without_languages.push(value.to_lowercase()),
            (name, _) if ONLY_GITHUB.contains(&name) => self.only_github = true,
            _ => return false,
        }
        true
    }

    /// Patterns for git. None means all files.
    pub fn patterns(&self) -> Vec<String> {
        patterns(&self.languages)
    }

    pub fn patterns_without(&self) -> Vec<String> {
        patterns(&self.without_languages)
    }

    /// Whether a file fits `path:` and `-path:`.
    pub fn fits(&self, path: &str) -> bool {
        (self.paths.is_empty() || self.paths.iter().any(|p| path_fits(p, path)))
            && !self.without.iter().any(|p| path_fits(p, path))
    }
}

fn path_fits(pattern: &str, path: &str) -> bool {
    let (pattern, path) = (pattern.to_lowercase(), path.to_lowercase());
    let (from_top, pattern) = pattern.strip_prefix('/').map_or((false, &*pattern), |rest| (true, rest));
    if !pattern.contains(['*', '?']) {
        return if from_top { path.starts_with(pattern) } else { path.contains(pattern) };
    }
    let pattern: Vec<char> = pattern.chars().collect();
    let path: Vec<char> = path.chars().collect();
    let starts = (0..path.len()).filter(|at| *at == 0 || (!from_top && path[at - 1] == '/'));
    starts.into_iter().any(|at| glob(&pattern, &path[at..]))
}

/// `*` is anything but a slash, `**` anything, `?` one letter.
fn glob(pattern: &[char], text: &[char]) -> bool {
    // Which lengths of the text the pattern so far can stand for.
    let mut reach = vec![false; text.len() + 1];
    reach[0] = true;
    let mut at = 0;
    while at < pattern.len() {
        let deep = pattern[at] == '*' && pattern.get(at + 1) == Some(&'*');
        let mut next = vec![false; text.len() + 1];
        if pattern[at] == '*' {
            for i in 0..=text.len() {
                next[i] = reach[i] || (i > 0 && next[i - 1] && (deep || text[i - 1] != '/'));
            }
        } else {
            for i in 1..=text.len() {
                let same = if pattern[at] == '?' { text[i - 1] != '/' } else { pattern[at] == text[i - 1] };
                next[i] = reach[i - 1] && same;
            }
        }
        reach = next;
        at += 1 + usize::from(deep);
    }
    reach[text.len()]
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn text_is_taken_as_typed() {
        for (typed, text, regex) in [
            ("", "", false),
            ("  fn  main ", "fn  main", false),
            ("std::fs a:b", "std::fs a:b", false),
            ("\"path:src\"", "path:src", false),
            (r#""say \"hi\"""#, r#"say "hi""#, false),
            ("\"open", "\"open", false),
            ("\"a\" \"b\"", "\"a\" \"b\"", false),
            ("/fn \\w+ path:x/", "fn \\w+ path:x", true),
            (r"/a\/b/ lang:rs", "a/b", true),
            ("/", "/", false),
            ("//", "//", false),
            ("path:src lang:rust größe x", "größe x", false),
            ("a path:src b", "a b", false),
            ("a NOT b", "a NOT b", false),
            ("is: it", "is: it", false),
        ] {
            let query = CodeQuery::parse(typed);
            assert_eq!((&*query.text, query.regex), (text, regex), "{typed}");
            assert!(!query.only_github, "{typed}");
        }
    }

    #[test]
    fn qualifiers_are_taken_out() {
        let query = CodeQuery::parse("x path:\"a b\" -path:test NOT path:docs lang:Rust -language:md");
        let strings = |all: &[&str]| all.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(query.text, "x");
        assert_eq!(query.paths, ["a b"]);
        assert_eq!(query.without, ["test", "docs"]);
        assert_eq!(query.patterns(), ["*.rs"]);
        assert_eq!(query.patterns_without(), strings(&["*.md", "*.mdx", "*.markdown"]));
        assert_eq!(CodeQuery::parse("lang:foo").patterns(), ["*.foo"]);
        assert!(CodeQuery::parse("x org:acme").only_github);
    }

    #[test]
    fn paths_fit_as_on_github() {
        for (pattern, path, fits) in [
            ("src", "crates/ui/src/lib.rs", true),
            ("SRC/lib", "crates/ui/src/lib.rs", true),
            ("/src", "crates/ui/src/lib.rs", false),
            ("/crates", "crates/ui/src/lib.rs", true),
            ("*.rs", "crates/ui/src/lib.rs", true),
            ("*.rs", "a.rs.md", false),
            ("/*.rs", "src/lib.rs", false),
            ("/crates/*/lib.rs", "crates/ui/src/lib.rs", false),
            ("/crates/**/lib.rs", "crates/ui/src/lib.rs", true),
            ("l?b.rs", "src/lib.rs", true),
            ("ü*", "a/über.txt", true),
        ] {
            assert_eq!(path_fits(pattern, path), fits, "{pattern} {path}");
        }
    }
}
