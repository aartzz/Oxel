//! Jupyter notebooks: cells and their results. Scripts in results are dropped, and so are pictures from the network.

use serde_json::Value;

use super::decode;
use crate::html::{self, Block, Inline};

/// Parts that are shown.
const MAX_PARTS: usize = 5_000;
/// Text of one part that is shown, in bytes.
const MAX_TEXT: usize = 100_000;
/// Rows of a table that are shown. The whole table is drawn at once.
const MAX_ROWS: usize = 100;
/// Base64 payload of one inline image, in bytes (~16 MiB decoded).
const MAX_PICTURE_BASE64: usize = 24 << 20;
const MAX_PICTURE_BYTES: usize = 16 << 20;

#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Markdown(String),
    Code {
        count: Option<u64>,
        text: String,
    },
    /// Text that Jupyter leaves as it is.
    Raw(String),
    Output {
        text: String,
        error: bool,
    },
    /// Mostly tables, such as those of pandas.
    Html(Vec<Block>),
    /// A PNG, JPEG, GIF or WebP, not checked yet.
    Picture(Vec<u8>),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Notebook {
    /// The language of the code, as a file extension or a name.
    pub language: String,
    pub parts: Vec<Part>,
    /// There are more parts than are shown.
    pub cut: bool,
}

fn truncate_text(mut out: String) -> String {
    if out.len() > MAX_TEXT {
        out.truncate(out.floor_char_boundary(MAX_TEXT));
        out.push('…');
    }
    out
}

/// Text that is one string or a list of lines.
fn text(value: &Value) -> String {
    match value {
        Value::String(text) => {
            if text.len() <= MAX_TEXT {
                text.clone()
            } else {
                let mut out = text[..text.floor_char_boundary(MAX_TEXT)].to_string();
                out.push('…');
                out
            }
        }
        Value::Array(lines) => {
            let mut out = String::new();
            for line in lines.iter().filter_map(Value::as_str) {
                if out.len() + line.len() > MAX_TEXT {
                    let room = MAX_TEXT.saturating_sub(out.len());
                    out.push_str(&line[..line.floor_char_boundary(room)]);
                    out.push('…');
                    return out;
                }
                out.push_str(line);
            }
            out
        }
        _ => String::new(),
    }
}

/// Without the colors that a terminal would show, and with only the last state of a progress bar.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
        } else if chars.next_if_eq(&'[').is_some() {
            for c in chars.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
        }
    }
    let last = |line: &str| line.trim_end_matches('\r').rsplit('\r').next().unwrap_or_default().to_string();
    let lines: Vec<String> = out.trim_end().split('\n').map(last).collect();
    lines.join("\n")
}

/// Takes pictures out, which would come from the network, and cuts long tables.
fn tame(blocks: &mut Vec<Block>) {
    let words = |line: &mut Vec<Inline>| line.retain(|part| !matches!(part, Inline::Image(_)));
    for block in &mut *blocks {
        match block {
            Block::Para { text, .. } | Block::Heading { text, .. } => words(text),
            Block::Quote(blocks) | Block::Alert { blocks, .. } => tame(blocks),
            Block::Details { summary, blocks, .. } => {
                words(summary);
                tame(blocks);
            }
            Block::List { items, .. } => items.iter_mut().for_each(|item| tame(&mut item.blocks)),
            Block::Table { rows } => {
                rows.truncate(MAX_ROWS);
                rows.iter_mut().flatten().for_each(|cell| tame(&mut cell.blocks));
            }
            _ => {}
        }
    }
    // Drop embedded external media (e.g. `<video>`) and paragraphs that held only a picture.
    blocks.retain(|block| {
        !matches!(block, Block::Embed { .. }) && !matches!(block, Block::Para { text, .. } if text.is_empty())
    });
}

fn output(output: &Value) -> Option<Part> {
    let plain_text = |value: &Value, error| {
        let text = plain(&text(value));
        (!text.is_empty()).then_some(Part::Output { text, error })
    };
    match output["output_type"].as_str()? {
        "stream" => plain_text(&output["text"], output["name"] == "stderr"),
        "error" => {
            let lines = output["traceback"].as_array().into_iter().flatten();
            let lines: Vec<&str> = lines.filter_map(Value::as_str).collect();
            let name = |key: &str| output[key].as_str().unwrap_or_default();
            let text = match &lines[..] {
                [] => truncate_text(format!("{}: {}", name("ename"), name("evalue"))),
                lines => plain(&text(&lines.join("\n").into())),
            };
            Some(Part::Output { text, error: true })
        }
        "display_data" | "execute_result" | "pyout" => {
            let data = &output["data"];
            for kind in ["image/png", "image/jpeg", "image/gif", "image/webp"] {
                // Not cut like text: half a picture is none.
                let code: String = match &data[kind] {
                    Value::String(code) if code.len() <= MAX_PICTURE_BASE64 => code.clone(),
                    Value::Array(lines) => {
                        let mut buf = String::new();
                        let mut too_big = false;
                        for line in lines.iter().filter_map(Value::as_str) {
                            if buf.len() + line.len() > MAX_PICTURE_BASE64 {
                                too_big = true;
                                break;
                            }
                            buf.push_str(line);
                        }
                        if too_big {
                            continue;
                        }
                        buf
                    }
                    _ => continue,
                };
                if let Some(bytes) = decode(&code)
                    && bytes.len() <= MAX_PICTURE_BYTES
                {
                    return Some(Part::Picture(bytes));
                }
            }
            if !data["text/html"].is_null() {
                let mut blocks = html::parse(&text(&data["text/html"]));
                tame(&mut blocks);
                if !blocks.is_empty() {
                    return Some(Part::Html(blocks));
                }
            }
            if !data["text/markdown"].is_null() {
                return Some(Part::Markdown(text(&data["text/markdown"])));
            }
            plain_text(&data["text/plain"], false)
        }
        _ => None,
    }
}

impl Notebook {
    /// The error says what is wrong with the file.
    pub fn parse(file: &str) -> Result<Self, String> {
        let json: Value =
            serde_json::from_str(file).map_err(|e| format!("This notebook is damaged at line {}.", e.line()))?;
        // Notebooks before version 4 have their cells in worksheets.
        let sheets = json["worksheets"].as_array().and_then(|sheets| sheets.first());
        let cells = json["cells"].as_array().or_else(|| sheets?["cells"].as_array());
        let cells = cells.ok_or("This file isn't a notebook: it has no cells.")?;
        let about = &json["metadata"];
        let language = [&about["language_info"]["name"], &about["kernelspec"]["language"]];
        let language = language.into_iter().find_map(Value::as_str).unwrap_or("python").to_string();
        let mut parts = vec![];
        let mut cut = false;
        for cell in cells {
            if parts.len() >= MAX_PARTS {
                cut = true;
                break;
            }
            let source = text(&cell["source"]);
            match cell["cell_type"].as_str() {
                Some("markdown") if !source.trim().is_empty() => parts.push(Part::Markdown(source)),
                Some("code") => {
                    let source = if cell["source"].is_null() { text(&cell["input"]) } else { source };
                    let count = cell["execution_count"].as_u64().or(cell["prompt_number"].as_u64());
                    parts.push(Part::Code { count, text: source });
                    for raw in cell["outputs"].as_array().into_iter().flatten() {
                        if parts.len() >= MAX_PARTS {
                            cut = true;
                            break;
                        }
                        if let Some(part) = output(raw) {
                            parts.push(part);
                        }
                    }
                }
                Some("raw") if !source.trim().is_empty() => parts.push(Part::Raw(source)),
                _ => {}
            }
        }
        let cut = cut || parts.len() > MAX_PARTS || cells.len() > MAX_PARTS;
        parts.truncate(MAX_PARTS);
        Ok(Self { language, parts, cut })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn book(outputs: Value) -> String {
        json!({
            "metadata": { "language_info": { "name": "python" } }, "nbformat": 4,
            "cells": [
                { "cell_type": "markdown", "source": ["# Burn\n", "of the *second* stage"] },
                { "cell_type": "code", "execution_count": 3, "source": "print(1)", "outputs": outputs },
            ],
        })
        .to_string()
    }

    fn result(data: Value) -> Part {
        let file = book(json!([{ "output_type": "execute_result", "data": data }]));
        Notebook::parse(&file).unwrap().parts.pop().unwrap()
    }

    #[test]
    fn cells_come_with_their_results() {
        let outputs = json!([
            { "output_type": "stream", "name": "stdout", "text": ["10%\r100%\n", "\u{1b}[31mred\u{1b}[0m\n"] },
            { "output_type": "error", "ename": "KeyError", "evalue": "'x'", "traceback": ["\u{1b}[0;31mline", "two"] },
            { "output_type": "error", "ename": "KeyError", "evalue": "'x'", "traceback": [] },
        ]);
        let book = Notebook::parse(&book(outputs)).unwrap();
        let error = |text: &str| Part::Output { text: text.into(), error: true };
        assert_eq!(
            book.parts,
            [
                Part::Markdown("# Burn\nof the *second* stage".into()),
                Part::Code { count: Some(3), text: "print(1)".into() },
                Part::Output { text: "100%\nred".into(), error: false },
                error("line\ntwo"),
                error("KeyError: 'x'"),
            ]
        );
    }

    #[test]
    fn the_best_form_of_a_result_is_taken() {
        assert_eq!(result(json!({ "image/png": "aGV5\n", "text/plain": "<Figure>" })), Part::Picture(b"hey".into()));
        assert_eq!(
            result(json!({ "image/png": "%%%", "text/plain": "<Figure>" })),
            Part::Output { text: "<Figure>".into(), error: false }
        );
        let html = "<script>alert(1)</script><video src='https://a.example/track.mp4'></video><img src='https://a.example/x.png'><table><tr><td><img src='https://a.example/y.png'>7</td></tr></table>";
        let Part::Html(blocks) = result(json!({ "text/html": html })) else { panic!() };
        let all = format!("{blocks:?}");
        assert_eq!(blocks.len(), 1);
        assert!(
            all.contains('7') && !all.contains("a.example") && !all.contains("alert") && !all.contains("Embed"),
            "{all}"
        );
    }

    #[test]
    fn broken_files_give_a_message() {
        let whole = book(json!([{ "output_type": "stream", "text": 7 }, 5, null]));
        assert!(Notebook::parse(&whole).is_ok());
        for end in 0..whole.len() {
            assert!(Notebook::parse(&whole[..end]).is_err());
        }
        assert_eq!(Notebook::parse("{\n\"a\": }").unwrap_err(), "This notebook is damaged at line 2.");
        assert!(Notebook::parse("[]").unwrap_err().contains("no cells"));
        // Deeper than the parser goes.
        assert!(Notebook::parse(&"[".repeat(1_000_000)).is_err());
    }
}
