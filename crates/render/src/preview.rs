//! Markdown as HTML, for the time until GitHub's own version of it arrives.

use pulldown_cmark::{Event, Options, Parser, html};

/// `breaks` keeps line breaks, as GitHub does in comments but not in files.
pub fn preview(text: &str, breaks: bool) -> String {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_GFM;
    let events = Parser::new_ext(text, options).map(|event| match event {
        Event::SoftBreak if breaks => Event::HardBreak,
        event => event,
    });
    let mut out = String::with_capacity(text.len() * 3 / 2);
    html::push_html(&mut out, events);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_keep_their_lines_and_files_dont() {
        assert_eq!(preview("a\n**b**", true), "<p>a<br />\n<strong>b</strong></p>\n");
        assert_eq!(preview("a\nb", false), "<p>a\nb</p>\n");
        assert!(preview("|a|\n|-|\n|b|", false).contains("<td>b</td>"));
    }
}
