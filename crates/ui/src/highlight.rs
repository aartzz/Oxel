//! Syntax colors for code that GitHub doesn't color for us, such as diffs.

use std::ops::Range;

use gpui_kit::{
    HighlightStyle, Hsla,
    base::input::HighlightStyleResolver,
    component::{Rope, highlighter::SyntaxHighlighter},
};

use crate::theme::{Palette, color};

struct GitHubColors<'a>(&'a Palette);

impl HighlightStyleResolver for GitHubColors<'_> {
    fn style(&self, name: &str) -> Option<HighlightStyle> {
        let p = self.0;
        let hex = match name {
            "string.regex" | "string.escape" | "string.special" => p.prettylights_syntax_string_regexp,
            "variable.special" => p.prettylights_syntax_constant,
            _ => match name.split('.').next().unwrap_or(name) {
                "comment" => p.prettylights_syntax_comment,
                "keyword" | "preproc" => p.prettylights_syntax_keyword,
                "string" | "text" => p.prettylights_syntax_string,
                "constant" | "boolean" | "number" | "property" | "operator" | "label" | "variant" | "enum" => {
                    p.prettylights_syntax_constant
                }
                "function" | "constructor" | "attribute" => p.prettylights_syntax_entity,
                "type" => p.prettylights_syntax_variable,
                "tag" => p.prettylights_syntax_entity_tag,
                "title" => p.prettylights_syntax_markup_heading,
                "link_uri" | "link_text" => p.fg_note,
                _ => return None,
            },
        };
        Some(HighlightStyle { color: Some(color(hex)), ..Default::default() })
    }
}

/// The language of a file, by name. `None` if there are no colors for it.
pub fn language(path: &str) -> Option<&'static str> {
    let file = path.rsplit('/').next().unwrap_or(path);
    match file {
        "Makefile" | "GNUmakefile" => return Some("make"),
        "CMakeLists.txt" => return Some("cmake"),
        "Cargo.lock" | "poetry.lock" => return Some("toml"),
        ".bashrc" | ".zshrc" | ".profile" => return Some("bash"),
        "Gemfile" | "Rakefile" | "Podfile" => return Some("ruby"),
        _ => {}
    }
    Some(match file.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "rs" => "rust",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "tsx",
        "js" | "jsx" | "mjs" | "cjs" => "javascript",
        "py" | "pyi" => "python",
        "go" => "go",
        "c" | "h" => "c",
        "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" | "mm" | "metal" => "cpp",
        "cs" => "csharp",
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "swift" => "swift",
        "rb" | "gemspec" => "ruby",
        "php" => "php",
        "scala" | "sbt" => "scala",
        "ex" | "exs" => "elixir",
        "lua" => "lua",
        "zig" => "zig",
        "sh" | "bash" | "zsh" => "bash",
        "sql" => "sql",
        "html" | "htm" | "vue" => "html",
        "svelte" => "svelte",
        "astro" => "astro",
        "css" | "scss" | "less" => "css",
        "json" | "jsonc" | "json5" => "json",
        "yml" | "yaml" => "yaml",
        "toml" => "toml",
        "md" | "mdx" | "markdown" => "markdown",
        "graphql" | "gql" => "graphql",
        "proto" => "proto",
        "mk" => "make",
        "cmake" => "cmake",
        "diff" | "patch" => "diff",
        _ => return None,
    })
}

/// Colors lines of code that belong together. Takes a while: call it off the main thread.
pub fn highlight(language: &str, lines: &[String], palette: &Palette) -> Vec<Vec<(Range<usize>, Hsla)>> {
    let mut out = vec![vec![]; lines.len()];
    let mut starts = Vec::with_capacity(lines.len());
    let mut text = String::new();
    for line in lines {
        starts.push(text.len());
        text.push_str(line);
        text.push('\n');
    }
    if text.is_empty() {
        return out;
    }
    let mut highlighter = SyntaxHighlighter::new(language);
    highlighter.update(None, &Rope::from_str(&text), None);
    for (range, style) in highlighter.styles(&(0..text.len()), &GitHubColors(palette)) {
        let Some(color) = style.color else { continue };
        let mut line = starts.partition_point(|&start| start <= range.start) - 1;
        while line < lines.len() && starts[line] < range.end {
            let (start, len) = (starts[line], lines[line].len());
            let from = range.start.max(start) - start;
            let to = range.end.min(start + len).saturating_sub(start);
            if from < to {
                out[line].push((from..to, color));
            }
            line += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::palette;

    #[test]
    fn colors_land_on_the_right_line() {
        let lines = ["/* one".to_string(), "two */ let x = \"ü\";".to_string(), String::new()];
        let p = palette("dark").unwrap();
        let spans = highlight("rust", &lines, p);
        let comment = color(p.prettylights_syntax_comment);
        assert!(spans[0].contains(&(0..6, comment)), "{spans:?}");
        assert!(spans[1].contains(&(0..6, comment)), "{spans:?}");
        let string = color(p.prettylights_syntax_string);
        assert!(spans[1].iter().any(|(r, c)| *c == string && lines[1][r.clone()].contains('ü')), "{spans:?}");
        assert!(spans[2].is_empty());
    }

    #[test]
    fn knows_files_by_name() {
        assert_eq!(language("src/a.rs"), Some("rust"));
        assert_eq!(language("a/Makefile"), Some("make"));
        assert_eq!(language("logo.png"), None);
        assert_eq!(language("LICENSE"), None);
    }
}
