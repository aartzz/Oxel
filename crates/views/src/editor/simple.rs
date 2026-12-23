//! What a text will roughly look like, without asking GitHub: for the moment before its answer
//! comes, and for when there is no connection.

use pulldown_cmark::{Options, Parser, html};

/// GitHub-flavored Markdown as HTML. Names, numbers and emoji stay as they were typed, because
/// only GitHub knows what they stand for.
pub fn html(text: &str) -> String {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_GFM;
    let mut out = String::new();
    // A comment keeps the line breaks that were typed, unlike a file.
    let parts = Parser::new_ext(text, options).map(|part| match part {
        pulldown_cmark::Event::SoftBreak => pulldown_cmark::Event::HardBreak,
        other => other,
    });
    html::push_html(&mut out, parts);
    out
}

#[cfg(test)]
mod tests {
    use render::html::{Block, parse};

    use super::*;

    #[test]
    fn it_knows_what_github_adds_to_markdown() {
        let out = html("a\nb ~~c~~\n\n- [x] done\n- [ ] open\n\n| x | y |\n|---|---|\n| 1 | 2 |\n");
        for part in ["a<br />\nb <del>c</del>", "type=\"checkbox\"", "checked", "<table>", "<td>2</td>"] {
            assert!(out.contains(part), "{part} is missing in {out}");
        }
        let blocks = parse(&out);
        assert!(blocks.iter().any(|block| matches!(block, Block::Table { .. })));
    }

    #[test]
    fn code_is_not_read_as_html() {
        let out = html("```rust\nVec<u8>\n```\n`a<b>`");
        assert!(out.contains("Vec&lt;u8&gt;") && out.contains("<code>a&lt;b&gt;</code>"), "{out}");
    }
}
