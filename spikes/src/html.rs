//! GitHub's rendered HTML -> a small block model.
use html5ever::{parse_document, tendril::TendrilSink};
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use std::collections::BTreeMap;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Style { pub bold: bool, pub italic: bool, pub strike: bool, pub code: bool, pub small: bool, pub link: Option<String>, pub color: Option<u32>, pub bg: Option<u32> }
#[derive(Clone, Debug)]
pub enum Inline { Text(String, Style), Image { src: String, alt: String, w: Option<f32>, h: Option<f32>, link: Option<String> }, Break }
#[derive(Debug)]
pub struct Item { pub task: Option<bool>, pub blocks: Vec<Block> }
#[derive(Debug)]
pub struct Cell { pub head: bool, pub blocks: Vec<Block> }
#[derive(Debug)]
pub enum Block {
    Para { text: Vec<Inline>, center: bool },
    Heading(u8, Vec<Inline>, bool),
    Code(Vec<Inline>),
    List { ordered: Option<usize>, items: Vec<Item> },
    Quote(Vec<Block>),
    Alert(String, Vec<Block>),
    Table(Vec<Vec<Cell>>),
    Details { summary: Vec<Inline>, open: bool, blocks: Vec<Block> },
    /// Content GitHub itself draws with a script: mermaid, math, maps, video.
    Rich(String, String),
    Rule,
}

#[derive(Default)]
pub struct Parser { pub unknown: BTreeMap<String, usize> }
#[derive(Clone, Default)]
struct Ctx { style: Style, center: bool, pre: bool }

fn attr(n: &Handle, name: &str) -> Option<String> {
    match &n.data { NodeData::Element { attrs, .. } => attrs.borrow().iter().find(|a| &*a.name.local == name).map(|a| a.value.to_string()), _ => None }
}
fn tag(n: &Handle) -> Option<String> {
    match &n.data { NodeData::Element { name, .. } => Some(name.local.to_string()), _ => None }
}
fn class(n: &Handle) -> String { attr(n, "class").unwrap_or_default() }
fn find(n: &Handle, want: &str) -> Option<Handle> {
    if tag(n).as_deref() == Some(want) { return Some(n.clone()) }
    n.children.borrow().iter().find_map(|c| find(c, want))
}
fn text_of(n: &Handle, out: &mut String) {
    if let NodeData::Text { contents } = &n.data { out.push_str(&contents.borrow()) }
    for c in n.children.borrow().iter() { text_of(c, out) }
}

/// GitHub's light theme colors for its syntax highlighting classes.
fn syntax(class: &str) -> (Option<u32>, Option<u32>) {
    match class.split(' ').next().unwrap_or("") {
        "pl-c" => (Some(0x59636e), None), "pl-c1" | "pl-ent" | "pl-mh" => (Some(0x0550ae), None),
        "pl-k" => (Some(0xcf222e), None), "pl-s" | "pl-pds" | "pl-sr" => (Some(0x0a3069), None),
        "pl-en" => (Some(0x6639ba), None), "pl-v" => (Some(0x953800), None), "pl-s1" | "pl-smi" => (Some(0x1f2328), None),
        "pl-md" => (Some(0x82071e), Some(0xffebe9)), "pl-mi1" => (Some(0x116329), Some(0xdafbe1)), _ => (None, None),
    }
}

fn flush(para: &mut Vec<Inline>, ctx: &Ctx, out: &mut Vec<Block>) {
    while matches!(para.last(), Some(Inline::Break)) { para.pop(); }
    if let Some(Inline::Text(t, _)) = para.last_mut() { let l = t.trim_end().len(); t.truncate(l); }
    let blank = para.iter().all(|i| matches!(i, Inline::Text(t, _) if t.trim().is_empty()) || matches!(i, Inline::Break));
    let text = std::mem::take(para);
    if !blank { out.push(Block::Para { text, center: ctx.center }); }
}

impl Parser {
    pub fn parse(&mut self, html: &str) -> Vec<Block> {
        let dom = parse_document(RcDom::default(), Default::default()).one(html);
        let mut out = vec![];
        self.blocks(&dom.document, &Ctx::default(), &mut out);
        out
    }

    fn blocks(&mut self, n: &Handle, ctx: &Ctx, out: &mut Vec<Block>) {
        let mut para = vec![];
        self.walk(n, ctx, &mut para, out);
        flush(&mut para, ctx, out);
    }

    fn inlines(&mut self, n: &Handle, ctx: &Ctx) -> Vec<Inline> {
        let (mut para, mut out) = (vec![], vec![]);
        self.walk(n, ctx, &mut para, &mut out);
        flush(&mut para, ctx, &mut out);
        let mut all = vec![];
        for b in out { match b { Block::Para { text, .. } | Block::Heading(_, text, _) | Block::Code(text) => all.extend(text), _ => {} } }
        all
    }

    fn walk(&mut self, n: &Handle, ctx: &Ctx, para: &mut Vec<Inline>, out: &mut Vec<Block>) {
        for c in n.children.borrow().iter() { self.node(c, ctx, para, out) }
    }

    fn node(&mut self, n: &Handle, ctx: &Ctx, para: &mut Vec<Inline>, out: &mut Vec<Block>) {
        if let NodeData::Text { contents } = &n.data {
            let raw = contents.borrow().to_string();
            let mut s = String::with_capacity(raw.len());
            if ctx.pre { s = raw.replace('\t', "    ") } else {
                let mut space = match para.last() { None | Some(Inline::Break) => true, Some(Inline::Text(t, _)) => t.ends_with(' '), _ => false };
                for ch in raw.chars() {
                    if ch.is_ascii_whitespace() { if !space { s.push(' ') } space = true } else { s.push(ch); space = false }
                }
            }
            if s.is_empty() { return }
            if let Some(Inline::Text(t, st)) = para.last_mut() && *st == ctx.style { t.push_str(&s) } else { para.push(Inline::Text(s, ctx.style.clone())) }
            return;
        }
        let Some(tag) = tag(n) else { return self.walk(n, ctx, para, out) };
        let cls = class(n);
        if cls.split(' ').any(|c| matches!(c, "anchor" | "sr-only" | "zeroclipboard-container")) { return }
        let styled = |f: &dyn Fn(&mut Style)| { let mut c = ctx.clone(); f(&mut c.style); c };
        let mut inner = ctx.clone();
        if let Some(a) = attr(n, "align") { inner.center = a == "center" }
        match tag.as_str() {
            "script" | "style" | "template" | "svg" | "clipboard-copy" | "head" | "source" | "input" => {}
            "b" | "strong" => self.walk(n, &styled(&|s| s.bold = true), para, out),
            "i" | "em" => self.walk(n, &styled(&|s| s.italic = true), para, out),
            "del" | "s" => self.walk(n, &styled(&|s| s.strike = true), para, out),
            "code" | "tt" | "kbd" | "samp" => self.walk(n, &styled(&|s| s.code = true), para, out),
            "sup" | "sub" | "small" => self.walk(n, &styled(&|s| s.small = true), para, out),
            "a" => { let h = attr(n, "href"); self.walk(n, &styled(&|s| s.link = h.clone().filter(|h| !h.is_empty())), para, out) }
            "span" => { let (fg, bg) = syntax(&cls); self.walk(n, &styled(&|s| { s.color = fg.or(s.color); s.bg = bg.or(s.bg) }), para, out) }
            "br" => para.push(Inline::Break),
            "img" => {
                let num = |a: &str| attr(n, a).and_then(|v| v.trim_end_matches("px").parse().ok());
                para.push(Inline::Image { src: attr(n, "src").unwrap_or_default(), alt: attr(n, "alt").unwrap_or_default(), w: num("width"), h: num("height"), link: ctx.style.link.clone() })
            }
            "picture" | "themed-picture" => if let Some(i) = find(n, "img") { self.node(&i, ctx, para, out) },
            "g-emoji" | "relative-time" | "ins" | "u" | "abbr" | "font" | "html" | "body" | "section" if attr(n, "data-type").is_none() => self.walk(n, ctx, para, out),
            _ => {
                flush(para, ctx, out);
                match tag.as_str() {
                    "p" | "center" | "article" | "div" | "dl" | "dt" | "dd" | "markdown-accessiblity-table" | "figure" | "address" => {
                        if tag == "center" { inner.center = true }
                        if cls.contains("markdown-alert-title") { return }
                        if let Some(kind) = cls.split(' ').find_map(|c| c.strip_prefix("markdown-alert-")) {
                            let mut b = vec![]; self.blocks(n, &inner, &mut b); out.push(Block::Alert(kind.into(), b));
                        } else { self.blocks(n, &inner, out) }
                    }
                    "section" => {
                        let mut src = String::new();
                        if let Some(p) = find(n, "pre") { text_of(&p, &mut src) }
                        out.push(Block::Rich(attr(n, "data-type").unwrap_or_default(), src))
                    }
                    "video" => out.push(Block::Rich("video".into(), attr(n, "src").unwrap_or_default())),
                    "math-renderer" => { let mut s = String::new(); text_of(n, &mut s); out.push(Block::Rich("math".into(), s)) }
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => { let t = self.inlines(n, &inner); if !t.is_empty() { out.push(Block::Heading(tag.as_bytes()[1] - b'0', t, inner.center)) } }
                    "pre" => { inner.pre = true; inner.style = Style::default(); let t = self.inlines(n, &inner); out.push(Block::Code(t.into_iter().map(|i| match i { Inline::Text(t, mut s) => { s.code = false; Inline::Text(t, s) } o => o }).collect())) }
                    "ul" | "ol" => {
                        let mut items = vec![];
                        for li in n.children.borrow().iter().filter(|c| self::tag(c).as_deref() == Some("li")) {
                            let task = class(li).contains("task-list-item").then(|| find(li, "input").is_some_and(|i| attr(&i, "checked").is_some()));
                            let mut b = vec![]; self.blocks(li, &inner, &mut b); items.push(Item { task, blocks: b });
                        }
                        let start = attr(n, "start").and_then(|s| s.parse().ok()).unwrap_or(1);
                        out.push(Block::List { ordered: (tag == "ol").then_some(start), items })
                    }
                    "blockquote" => { let mut b = vec![]; self.blocks(n, &inner, &mut b); out.push(Block::Quote(b)) }
                    "table" => { let mut rows = vec![]; self.rows(n, &inner, &mut rows); out.push(Block::Table(rows)) }
                    "details" => {
                        let mut summary = vec![]; let mut b = vec![]; let mut p = vec![];
                        for c in n.children.borrow().iter() {
                            if self::tag(c).as_deref() == Some("summary") { summary = self.inlines(c, &inner) } else { self.node(c, &inner, &mut p, &mut b) }
                        }
                        flush(&mut p, &inner, &mut b);
                        out.push(Block::Details { summary, open: attr(n, "open").is_some(), blocks: b })
                    }
                    "hr" => out.push(Block::Rule),
                    other => { *self.unknown.entry(other.into()).or_default() += 1; self.blocks(n, &inner, out) }
                }
            }
        }
    }

    fn rows(&mut self, n: &Handle, ctx: &Ctx, rows: &mut Vec<Vec<Cell>>) {
        for c in n.children.borrow().iter() {
            match tag(c).as_deref() {
                Some("tr") => {
                    let mut row = vec![];
                    for d in c.children.borrow().iter() {
                        let Some(t @ ("td" | "th")) = tag(d).as_deref().map(|t| if t == "th" { "th" } else if t == "td" { "td" } else { "" }) else { continue };
                        let mut cx = ctx.clone(); cx.center = attr(d, "align").as_deref() == Some("center"); cx.style.bold = t == "th";
                        let mut b = vec![]; self.blocks(d, &cx, &mut b); row.push(Cell { head: t == "th", blocks: b });
                    }
                    rows.push(row)
                }
                Some(_) => self.rows(c, ctx, rows),
                None => {}
            }
        }
    }
}
