//! Parser for GitHub's rendered HTML (`body_html`, rendered READMEs) into plain block and inline data.

use html5ever::{parse_document, tendril::TendrilSink};
use markup5ever_rcdom::{Handle, NodeData, RcDom};

use crate::links::FilePlace;

/// Maximum DOM nesting depth before flattening subtrees to plain text.
const MAX_DEPTH: usize = 200;

/// Horizontal text or element alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// Kind of a GitHub Markdown alert callout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

/// A top-level or nested block element in rendered GitHub HTML.
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Para {
        text: Vec<Inline>,
        align: Align,
    },
    Heading {
        level: u8,
        text: Vec<Inline>,
        align: Align,
        /// Heading fragment anchor with any `"user-content-"` prefix stripped.
        anchor: Option<String>,
    },
    Code {
        /// Language identifier, e.g. from `highlight-source-xxx` or `<pre lang=...>`.
        lang: Option<String>,
        text: Vec<Span>,
    },
    /// A change that a review comment suggests. Each line is a list of spans.
    Suggestion {
        removed: Vec<Vec<Span>>,
        added: Vec<Vec<Span>>,
    },
    List {
        /// Starting number when ordered (`<ol>`), or `None` when unordered (`<ul>`).
        start: Option<u32>,
        items: Vec<ListItem>,
    },
    Quote(Vec<Block>),
    Alert {
        kind: AlertKind,
        blocks: Vec<Block>,
    },
    Table {
        rows: Vec<Vec<Cell>>,
    },
    Details {
        summary: Vec<Inline>,
        open: bool,
        blocks: Vec<Block>,
    },
    /// Mermaid, math, maps and so on, with its source.
    Embed {
        kind: String,
        source: String,
    },
    Rule,
}

/// An item in an ordered or unordered list.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ListItem {
    /// Checkbox state for task list items (`Some(true)` if checked, `Some(false)` if unchecked).
    pub task: Option<bool>,
    /// The name of this place, for links inside the page.
    pub anchor: Option<String>,
    pub blocks: Vec<Block>,
}

/// A single cell in a table row.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Cell {
    pub header: bool,
    pub align: Align,
    pub blocks: Vec<Block>,
}

/// An inline element inside a paragraph, heading, or details summary.
#[derive(Debug, Clone, PartialEq)]
pub enum Inline {
    Text(Span),
    Image(Image),
    Break,
}

/// A run of styled text.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Span {
    pub text: String,
    pub style: Style,
}

/// An inline image, optionally wrapped in a link.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Image {
    /// Image source URL (keeps the camo/src URL; `data-canonical-src` is preferred only for `link`).
    pub src: String,
    pub alt: String,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub link: Option<String>,
    /// Explicit image alignment (`align=left` / `align=right` / `align=center`).
    pub align: Option<Align>,
    /// The address for the dark theme, if it has its own.
    pub dark: Option<String>,
    /// The address for the light theme, if it has its own.
    pub light: Option<String>,
    /// Shows only in the dark theme (`true`) or only in the light one.
    pub only: Option<bool>,
}

impl Image {
    /// Pick the address for the active theme, or fall back to `src`.
    pub fn address(&self, dark: bool) -> &str {
        let themed = if dark { self.dark.as_deref() } else { self.light.as_deref() };
        themed.unwrap_or(&self.src)
    }
}

/// Inline text formatting, link target, mention flag, and syntax highlight class.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub kbd: bool,
    pub small: bool,
    pub sup: bool,
    pub sub: bool,
    pub underline: bool,
    pub link: Option<String>,
    /// The name of this place, for links inside the page.
    pub anchor: Option<String>,
    /// True for `a.user-mention` and `a.team-mention`.
    pub mention: bool,
    /// TeX, with GitHub's signs around it.
    pub math: bool,
    pub syntax: Option<Syntax>,
}

/// Syntax highlighting token categories mapped from GitHub's `pl-*` classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Syntax {
    Comment,
    Constant,
    Entity,
    EntityTag,
    Keyword,
    String,
    StringRegexp,
    Variable,
    StorageImport,
    MarkupHeading,
    MarkupList,
    MarkupBold,
    MarkupItalic,
    Inserted,
    Deleted,
    Changed,
    Invalid,
}

/// Parse rendered GitHub HTML into a list of blocks.
pub fn parse(html: &str) -> Vec<Block> {
    parse_at(html, None)
}

/// The same for a file of a repository, whose links may lead to files beside it.
pub fn parse_at(html: &str, place: Option<&FilePlace>) -> Vec<Block> {
    let dom = parse_document(RcDom::default(), Default::default()).one(html);
    if let Some(place) = place {
        complete_links(&dom.document, place);
    }
    let mut out = Vec::new();
    blocks(&dom.document, &Ctx::default(), 0, &mut out);
    drop_dom_iteratively(dom.document);
    out
}

/// Index of the top-level block that contains `anchor`, at any depth.
pub fn place_of(blocks: &[Block], anchor: &str) -> Option<usize> {
    blocks.iter().position(|b| block_has_anchor(b, anchor)).or_else(|| heading_called(blocks, anchor))
}

/// GitHub only names the headings of files. Elsewhere the name is worked out as it does there: a second
/// heading with the same text gets "-1" behind it.
fn heading_called(blocks: &[Block], anchor: &str) -> Option<usize> {
    let mut seen = std::collections::HashMap::new();
    blocks.iter().position(|block| {
        let Block::Heading { text, anchor: None, .. } = block else { return false };
        let words: String = text
            .iter()
            .map(|part| match part {
                Inline::Text(span) => span.text.as_str(),
                _ => "",
            })
            .collect();
        let name: String = words
            .trim()
            .to_lowercase()
            .chars()
            .filter_map(|c| match c {
                ' ' => Some('-'),
                '-' | '_' => Some(c),
                c => c.is_alphanumeric().then_some(c),
            })
            .collect();
        let count = seen.entry(name.clone()).or_insert(0);
        let own = if *count == 0 { name } else { format!("{name}-{count}") };
        *count += 1;
        own == anchor
    })
}

fn inlines_have_anchor(inlines: &[Inline], anchor: &str) -> bool {
    inlines.iter().any(|item| matches!(item, Inline::Text(span) if span.style.anchor.as_deref() == Some(anchor)))
}

fn block_has_anchor(block: &Block, anchor: &str) -> bool {
    match block {
        Block::Para { text, .. } => inlines_have_anchor(text, anchor),
        Block::Heading { text, anchor: h_anchor, .. } => {
            h_anchor.as_deref() == Some(anchor) || inlines_have_anchor(text, anchor)
        }
        Block::Code { text, .. } => text.iter().any(|s| s.style.anchor.as_deref() == Some(anchor)),
        Block::Suggestion { removed, added } => {
            removed.iter().chain(added).flatten().any(|s| s.style.anchor.as_deref() == Some(anchor))
        }
        Block::List { items, .. } => items.iter().any(|item| {
            item.anchor.as_deref() == Some(anchor) || item.blocks.iter().any(|b| block_has_anchor(b, anchor))
        }),
        Block::Quote(blocks) | Block::Alert { blocks, .. } => blocks.iter().any(|b| block_has_anchor(b, anchor)),
        Block::Table { rows } => {
            rows.iter().flatten().any(|cell| cell.blocks.iter().any(|b| block_has_anchor(b, anchor)))
        }
        Block::Details { summary, blocks, .. } => {
            inlines_have_anchor(summary, anchor) || blocks.iter().any(|b| block_has_anchor(b, anchor))
        }
        Block::Embed { .. } | Block::Rule => false,
    }
}

/// Detach all DOM children iteratively so dropping deeply nested trees cannot overflow the stack.
/// Makes full addresses of links and pictures that are relative to the file.
fn complete_links(root: &Handle, place: &FilePlace) {
    let mut stack = vec![root.clone()];
    while let Some(node) = stack.pop() {
        if let NodeData::Element { attrs, .. } = &node.data {
            for attr in attrs.borrow_mut().iter_mut() {
                let full = match &*attr.name.local {
                    "href" => place.link(&attr.value),
                    "src" => place.picture(&attr.value),
                    "srcset" => first_srcset_url(&attr.value).and_then(|url| place.picture(&url)),
                    _ => None,
                };
                if let Some(full) = full {
                    attr.value = full.into();
                }
            }
        }
        stack.extend(node.children.borrow().iter().cloned());
    }
}

fn drop_dom_iteratively(root: Handle) {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        let children = std::mem::take(&mut *node.children.borrow_mut());
        stack.extend(children);
    }
}

#[derive(Clone, Default)]
struct Ctx {
    style: Style,
    align: Align,
    pre: bool,
    in_pl_s: bool,
    in_inline: bool,
    code_lang: Option<String>,
}

fn attr(node: &Handle, name: &str) -> Option<String> {
    match &node.data {
        NodeData::Element { attrs, .. } => {
            attrs.borrow().iter().find(|a| &*a.name.local == name).map(|a| a.value.to_string())
        }
        _ => None,
    }
}

fn tag_name(node: &Handle) -> Option<String> {
    match &node.data {
        NodeData::Element { name, .. } => Some(name.local.to_string()),
        _ => None,
    }
}

fn class_list(node: &Handle) -> String {
    attr(node, "class").unwrap_or_default()
}

fn has_class(classes: &str, target: &str) -> bool {
    classes.split_whitespace().any(|c| c == target)
}

fn parse_align(value: &str) -> Option<Align> {
    match value.trim().to_ascii_lowercase().as_str() {
        "left" => Some(Align::Left),
        "center" => Some(Align::Center),
        "right" => Some(Align::Right),
        _ => None,
    }
}

fn element_align(node: &Handle) -> Option<Align> {
    if let Some(a) = attr(node, "align").and_then(|v| parse_align(&v)) {
        return Some(a);
    }
    if let Some(style) = attr(node, "style") {
        for decl in style.split(';') {
            let mut parts = decl.splitn(2, ':');
            let Some(prop) = parts.next() else { continue };
            let Some(val) = parts.next() else { continue };
            if prop.trim().eq_ignore_ascii_case("text-align")
                && let Some(a) = parse_align(val)
            {
                return Some(a);
            }
        }
    }
    None
}

fn should_skip_element(tag: &str, classes: &str) -> bool {
    if matches!(tag, "script" | "style" | "template" | "svg" | "clipboard-copy" | "head" | "source" | "input") {
        return true;
    }
    if classes.split_whitespace().any(|c| matches!(c, "zeroclipboard-container" | "sr-only")) {
        return true;
    }
    tag == "a" && has_class(classes, "anchor")
}

/// Iteratively find the first descendant (or self) matching `want`.
fn find_tag(root: &Handle, want: &str) -> Option<Handle> {
    let mut stack = vec![root.clone()];
    while let Some(node) = stack.pop() {
        if tag_name(&node).as_deref() == Some(want) {
            return Some(node);
        }
        let children = node.children.borrow();
        for child in children.iter().rev() {
            stack.push(child.clone());
        }
    }
    None
}

/// Iteratively collect all text content under `root`, ignoring skipped elements.
fn collect_text(root: &Handle) -> String {
    let mut out = String::new();
    let mut stack = vec![root.clone()];
    while let Some(node) = stack.pop() {
        match &node.data {
            NodeData::Text { contents } => out.push_str(&contents.borrow()),
            NodeData::Element { name, .. } => {
                let classes = class_list(&node);
                if should_skip_element(&name.local, &classes) {
                    continue;
                }
                let children = node.children.borrow();
                for child in children.iter().rev() {
                    stack.push(child.clone());
                }
            }
            _ => {
                let children = node.children.borrow();
                for child in children.iter().rev() {
                    stack.push(child.clone());
                }
            }
        }
    }
    out
}

/// Iteratively collect raw text under `root` (including inside `<pre>`), skipping only non-content tags.
fn collect_raw_text(root: &Handle) -> String {
    let mut out = String::new();
    let mut stack = vec![root.clone()];
    while let Some(node) = stack.pop() {
        match &node.data {
            NodeData::Text { contents } => out.push_str(&contents.borrow()),
            NodeData::Element { name, .. } => {
                if matches!(&*name.local, "script" | "style" | "template" | "svg" | "clipboard-copy") {
                    continue;
                }
                let children = node.children.borrow();
                for child in children.iter().rev() {
                    stack.push(child.clone());
                }
            }
            _ => {
                let children = node.children.borrow();
                for child in children.iter().rev() {
                    stack.push(child.clone());
                }
            }
        }
    }
    out
}

fn syntax_from_classes(classes: &str, in_pl_s: bool) -> Option<Syntax> {
    let mut found = None;
    for cls in classes.split_whitespace() {
        let mapped = match cls {
            "pl-c" => Some(Syntax::Comment),
            "pl-c1" => Some(Syntax::Constant),
            "pl-e" | "pl-en" => Some(Syntax::Entity),
            "pl-ent" => Some(Syntax::EntityTag),
            "pl-k" => Some(Syntax::Keyword),
            "pl-s" | "pl-pds" => Some(Syntax::String),
            "pl-sr" | "pl-cce" => Some(Syntax::StringRegexp),
            "pl-v" | "pl-smw" => Some(Syntax::Variable),
            "pl-smi" => Some(Syntax::StorageImport),
            "pl-s1" if in_pl_s => Some(Syntax::StorageImport),
            "pl-mh" => Some(Syntax::MarkupHeading),
            "pl-ml" => Some(Syntax::MarkupList),
            "pl-mb" => Some(Syntax::MarkupBold),
            "pl-mi" => Some(Syntax::MarkupItalic),
            "pl-mi1" => Some(Syntax::Inserted),
            "pl-md" => Some(Syntax::Deleted),
            "pl-mc" => Some(Syntax::Changed),
            "pl-bu" | "pl-ii" => Some(Syntax::Invalid),
            _ => None,
        };
        if mapped.is_some() {
            found = mapped;
        }
    }
    found
}

fn alert_kind_from_classes(classes: &str) -> Option<AlertKind> {
    for cls in classes.split_whitespace() {
        if let Some(kind) = cls.strip_prefix("markdown-alert-") {
            return match kind {
                "note" => Some(AlertKind::Note),
                "tip" => Some(AlertKind::Tip),
                "important" => Some(AlertKind::Important),
                "warning" => Some(AlertKind::Warning),
                "caution" => Some(AlertKind::Caution),
                _ => None,
            };
        }
    }
    None
}

fn highlight_lang_from_classes(classes: &str) -> Option<String> {
    classes.split_whitespace().find_map(|c| c.strip_prefix("highlight-source-")).map(str::to_string)
}

fn strip_user_content_prefix(id: &str) -> String {
    id.strip_prefix("user-content-").unwrap_or(id).to_string()
}

fn normalize_link(href: String) -> String {
    match href.strip_prefix('#') {
        Some(frag) => format!("#{}", strip_user_content_prefix(frag)),
        None => href,
    }
}

fn anchor_from_element(node: &Handle) -> Option<String> {
    if let Some(id) = attr(node, "id").filter(|s| !s.is_empty()) {
        return Some(strip_user_content_prefix(&id));
    }
    if let Some(href) = attr(node, "href")
        && let Some(frag) = href.strip_prefix('#').filter(|s| !s.is_empty())
    {
        return Some(strip_user_content_prefix(frag));
    }
    None
}

fn heading_anchor(heading: &Handle) -> Option<String> {
    if let Some(id) = attr(heading, "id").filter(|s| !s.is_empty()) {
        return Some(strip_user_content_prefix(&id));
    }
    for child in heading.children.borrow().iter() {
        if tag_name(child).as_deref() == Some("a") && has_class(&class_list(child), "anchor") {
            return anchor_from_element(child);
        }
    }
    None
}

/// Push text into `para`, collapsing whitespace across element borders unless `ctx.pre` is set,
/// and merging adjacent spans with identical styles.
fn push_text(raw: &str, ctx: &Ctx, para: &mut Vec<Inline>) {
    let text = if ctx.pre {
        raw.to_string()
    } else {
        let mut s = String::with_capacity(raw.len());
        let mut prev_space = match para.last() {
            None | Some(Inline::Break) => true,
            Some(Inline::Text(span)) => span.text.ends_with(' '),
            Some(Inline::Image(_)) => false,
        };
        for ch in raw.chars() {
            if ch.is_ascii_whitespace() {
                if !prev_space {
                    s.push(' ');
                    prev_space = true;
                }
            } else {
                s.push(ch);
                prev_space = false;
            }
        }
        s
    };

    if text.is_empty() {
        return;
    }

    if let Some(Inline::Text(last)) = para.last_mut()
        && last.style == ctx.style
    {
        last.text.push_str(&text);
    } else {
        para.push(Inline::Text(Span { text, style: ctx.style.clone() }));
    }
}

fn trim_trailing_inlines(para: &mut Vec<Inline>) {
    loop {
        match para.last_mut() {
            Some(Inline::Break) => {
                para.pop();
            }
            Some(Inline::Text(span)) => {
                let trimmed_len = span.text.trim_end().len();
                if trimmed_len == 0 {
                    para.pop();
                } else {
                    span.text.truncate(trimmed_len);
                    break;
                }
            }
            _ => break,
        }
    }
}

fn flush_para(para: &mut Vec<Inline>, ctx: &Ctx, out: &mut Vec<Block>) {
    if !ctx.pre {
        trim_trailing_inlines(para);
    }
    let text = std::mem::take(para);
    if !text.is_empty() {
        out.push(Block::Para { text, align: ctx.align });
    }
}

fn blocks(node: &Handle, ctx: &Ctx, depth: usize, out: &mut Vec<Block>) {
    let mut para = Vec::new();
    walk_children(node, ctx, depth, &mut para, out);
    flush_para(&mut para, ctx, out);
}

fn inlines(node: &Handle, ctx: &Ctx, depth: usize) -> Vec<Inline> {
    let mut inner = ctx.clone();
    inner.in_inline = true;
    let mut para = Vec::new();
    let mut extra = Vec::new();
    walk_children(node, &inner, depth, &mut para, &mut extra);
    flush_para(&mut para, &inner, &mut extra);

    let mut all = Vec::new();
    for block in extra {
        match block {
            Block::Para { text, .. } | Block::Heading { text, .. } => {
                for item in text {
                    push_inline_merged(item, &mut all);
                }
            }
            Block::Code { text, .. } => {
                for span in text {
                    push_inline_merged(Inline::Text(span), &mut all);
                }
            }
            _ => {}
        }
    }
    all
}

fn push_inline_merged(item: Inline, out: &mut Vec<Inline>) {
    if let Inline::Text(span) = item {
        if span.text.is_empty() {
            return;
        }
        if let Some(Inline::Text(last)) = out.last_mut()
            && last.style == span.style
        {
            last.text.push_str(&span.text);
        } else {
            out.push(Inline::Text(span));
        }
    } else {
        out.push(item);
    }
}

fn walk_children(node: &Handle, ctx: &Ctx, depth: usize, para: &mut Vec<Inline>, out: &mut Vec<Block>) {
    if depth > MAX_DEPTH {
        let text = collect_text(node);
        push_text(&text, ctx, para);
        return;
    }
    for child in node.children.borrow().iter() {
        visit_node(child, ctx, depth + 1, para, out);
    }
}

fn is_block_tag(tag: &str) -> bool {
    matches!(
        tag,
        "div"
            | "section"
            | "p"
            | "ul"
            | "ol"
            | "dl"
            | "dt"
            | "dd"
            | "table"
            | "pre"
            | "blockquote"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "hr"
            | "details"
            | "center"
            | "article"
            | "figure"
            | "figcaption"
            | "header"
            | "footer"
            | "nav"
            | "main"
            | "aside"
            | "address"
            | "markdown-accessiblity-table"
    )
}

fn visit_node(node: &Handle, ctx: &Ctx, depth: usize, para: &mut Vec<Inline>, out: &mut Vec<Block>) {
    if depth > MAX_DEPTH {
        let text = collect_text(node);
        push_text(&text, ctx, para);
        return;
    }

    if let NodeData::Text { contents } = &node.data {
        push_text(&contents.borrow(), ctx, para);
        return;
    }

    let Some(tag) = tag_name(node) else {
        walk_children(node, ctx, depth, para, out);
        return;
    };

    let classes = class_list(node);
    if should_skip_element(&tag, &classes) {
        return;
    }

    let mut inner = ctx.clone();
    if let Some(a) = element_align(node) {
        inner.align = a;
    }
    if let Some(lang) = highlight_lang_from_classes(&classes) {
        inner.code_lang = Some(lang);
    }

    match tag.as_str() {
        // Inline formatting elements
        "b" | "strong" => {
            inner.style.bold = true;
            inner.in_inline = true;
            walk_children(node, &inner, depth, para, out);
        }
        "i" | "em" => {
            inner.style.italic = true;
            inner.in_inline = true;
            walk_children(node, &inner, depth, para, out);
        }
        "del" | "s" | "strike" => {
            inner.style.strike = true;
            inner.in_inline = true;
            walk_children(node, &inner, depth, para, out);
        }
        "code" | "tt" | "samp" => {
            if !inner.pre {
                inner.style.code = true;
            }
            inner.in_inline = true;
            walk_children(node, &inner, depth, para, out);
        }
        "kbd" => {
            inner.style.kbd = true;
            inner.in_inline = true;
            walk_children(node, &inner, depth, para, out);
        }
        "small" => {
            inner.style.small = true;
            inner.in_inline = true;
            walk_children(node, &inner, depth, para, out);
        }
        "sup" => {
            inner.style.sup = true;
            inner.in_inline = true;
            walk_children(node, &inner, depth, para, out);
        }
        "sub" => {
            inner.style.sub = true;
            inner.in_inline = true;
            walk_children(node, &inner, depth, para, out);
        }
        "u" | "ins" => {
            inner.style.underline = true;
            inner.in_inline = true;
            walk_children(node, &inner, depth, para, out);
        }
        "span" => {
            if let Some(syn) = syntax_from_classes(&classes, inner.in_pl_s) {
                inner.style.syntax = Some(syn);
            }
            if has_class(&classes, "pl-s") {
                inner.in_pl_s = true;
            }
            inner.in_inline = true;
            walk_children(node, &inner, depth, para, out);
        }
        "a" => {
            let href = attr(node, "href").filter(|h| !h.is_empty());
            if let Some(ref url) = href
                && url.contains("user-attachments")
                && find_tag(node, "video").is_some()
            {
                flush_para(para, ctx, out);
                emit_video_para(Some(url.clone()), &inner, out);
                return;
            }
            inner.style.link = href.map(normalize_link);
            if attr(node, "data-footnote-ref").is_some()
                && let Some(id) = attr(node, "id").filter(|s| !s.is_empty())
            {
                inner.style.anchor = Some(strip_user_content_prefix(&id));
            }
            if has_class(&classes, "user-mention") || has_class(&classes, "team-mention") {
                inner.style.mention = true;
            }
            inner.in_inline = true;
            walk_children(node, &inner, depth, para, out);
        }
        "br" => {
            if inner.pre {
                push_text("\n", &inner, para);
            } else {
                if let Some(Inline::Text(span)) = para.last_mut() {
                    let trimmed_len = span.text.trim_end().len();
                    if trimmed_len == 0 {
                        para.pop();
                    } else {
                        span.text.truncate(trimmed_len);
                    }
                }
                para.push(Inline::Break);
            }
        }
        "img" => {
            para.push(Inline::Image(build_image(node, ctx)));
        }
        "picture" | "themed-picture" => {
            if let Some(img) = find_tag(node, "img") {
                let mut image = build_image(&img, ctx);
                let (dark, light) = picture_sources(node);
                image.dark = dark;
                image.light = light;
                para.push(Inline::Image(image));
            }
        }
        "video" => {
            flush_para(para, ctx, out);
            let url = video_url(node).or_else(|| ctx.style.link.clone());
            emit_video_para(url, &inner, out);
        }
        "math-renderer" => {
            let source = collect_raw_text(node);
            let is_display = has_class(&classes, "js-display-math")
                || attr(node, "display").as_deref().is_some_and(|d| d.eq_ignore_ascii_case("block"));
            let is_inline = !is_display && (has_class(&classes, "js-inline-math") || ctx.in_inline || !para.is_empty());
            if is_inline {
                let mut math_ctx = inner.clone();
                math_ctx.style.code = true;
                math_ctx.style.math = true;
                push_text(source.trim(), &math_ctx, para);
            } else {
                flush_para(para, ctx, out);
                out.push(Block::Embed { kind: "math".to_string(), source: source.trim().to_string() });
            }
        }
        "g-emoji" | "html" | "body" => {
            walk_children(node, &inner, depth, para, out);
        }

        // Block-level elements
        _ if is_block_tag(&tag) => {
            flush_para(para, ctx, out);
            visit_block(node, &tag, &classes, &inner, depth, out);
        }

        // Unknown elements: descend into children without breaking the paragraph
        _ => {
            walk_children(node, &inner, depth, para, out);
        }
    }
}

fn visit_block(node: &Handle, tag: &str, classes: &str, ctx: &Ctx, depth: usize, out: &mut Vec<Block>) {
    match tag {
        "div" | "section" => {
            if has_class(classes, "markdown-alert-title") {
                return;
            }
            if tag == "section" && has_class(classes, "footnotes") {
                if !matches!(out.last(), Some(Block::Rule)) {
                    out.push(Block::Rule);
                }
                let mut foot_ctx = ctx.clone();
                foot_ctx.style.small = true;
                blocks(node, &foot_ctx, depth, out);
                return;
            }
            if has_class(classes, "js-suggested-changes-blob") {
                out.push(suggested_change(node, depth));
                return;
            }
            if attr(node, "data-type").is_some() || has_class(classes, "render-needs-enrichment") {
                let kind = attr(node, "data-type")
                    .or_else(|| find_tag(node, "pre").and_then(|p| attr(&p, "lang")))
                    .unwrap_or_else(|| "embed".to_string());
                let source = match find_tag(node, "pre") {
                    Some(pre) => collect_raw_text(&pre),
                    None => collect_raw_text(node).trim().to_string(),
                };
                out.push(Block::Embed { kind, source });
                return;
            }
            if let Some(kind) = alert_kind_from_classes(classes) {
                let mut inner_blocks = Vec::new();
                blocks(node, ctx, depth, &mut inner_blocks);
                out.push(Block::Alert { kind, blocks: inner_blocks });
                return;
            }
            if has_class(classes, "markdown-heading") {
                let mut inner_blocks = Vec::new();
                blocks(node, ctx, depth, &mut inner_blocks);
                let sibling_anchor = node
                    .children
                    .borrow()
                    .iter()
                    .find(|c| tag_name(c).as_deref() == Some("a") && has_class(&class_list(c), "anchor"))
                    .and_then(anchor_from_element);
                if let Some(anchor) = sibling_anchor {
                    for b in &mut inner_blocks {
                        if let Block::Heading { anchor: existing, .. } = b
                            && existing.is_none()
                        {
                            *existing = Some(anchor);
                            break;
                        }
                    }
                }
                out.extend(inner_blocks);
                return;
            }
            blocks(node, ctx, depth, out);
        }
        "p" => {
            if has_class(classes, "markdown-alert-title") {
                return;
            }
            let mut p_ctx = ctx.clone();
            p_ctx.in_inline = true;
            blocks(node, &p_ctx, depth, out);
        }
        "center" => {
            let mut c_ctx = ctx.clone();
            c_ctx.align = Align::Center;
            blocks(node, &c_ctx, depth, out);
        }
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let level = match tag {
                "h1" => 1,
                "h2" => 2,
                "h3" => 3,
                "h4" => 4,
                "h5" => 5,
                _ => 6,
            };
            let anchor = heading_anchor(node);
            let text = inlines(node, ctx, depth);
            if !text.is_empty() {
                out.push(Block::Heading { level, text, align: ctx.align, anchor });
            }
        }
        "pre" => {
            let pre_lang = attr(node, "lang").filter(|l| !l.is_empty());
            if pre_lang.as_deref() == Some("mermaid") {
                let source = collect_raw_text(node);
                out.push(Block::Embed { kind: "mermaid".to_string(), source });
                return;
            }
            let lang = pre_lang.or_else(|| ctx.code_lang.clone()).or_else(|| code_child_lang(node));
            let spans = extract_code_spans(node, depth);
            out.push(Block::Code { lang, text: spans });
        }
        "ul" | "ol" => {
            let mut items = Vec::new();
            for child in node.children.borrow().iter() {
                if tag_name(child).as_deref() == Some("li") {
                    let task = task_checkbox_state(child);
                    let anchor = attr(child, "id").filter(|s| !s.is_empty()).map(|id| strip_user_content_prefix(&id));
                    let mut item_blocks = Vec::new();
                    blocks(child, ctx, depth + 1, &mut item_blocks);
                    items.push(ListItem { task, anchor, blocks: item_blocks });
                }
            }
            let start = if tag == "ol" {
                Some(attr(node, "start").and_then(|s| s.parse::<u32>().ok()).unwrap_or(1))
            } else {
                None
            };
            out.push(Block::List { start, items });
        }
        "blockquote" => {
            let mut inner_blocks = Vec::new();
            blocks(node, ctx, depth, &mut inner_blocks);
            out.push(Block::Quote(inner_blocks));
        }
        "table" => {
            let mut rows = Vec::new();
            collect_table_rows(node, ctx, depth, &mut rows);
            out.push(Block::Table { rows });
        }
        "details" => {
            let mut summary = Vec::new();
            let mut inner_blocks = Vec::new();
            let mut para = Vec::new();
            let mut found_summary = false;
            for child in node.children.borrow().iter() {
                if !found_summary && tag_name(child).as_deref() == Some("summary") {
                    found_summary = true;
                    summary = inlines(child, ctx, depth + 1);
                } else {
                    visit_node(child, ctx, depth + 1, &mut para, &mut inner_blocks);
                }
            }
            flush_para(&mut para, ctx, &mut inner_blocks);
            out.push(Block::Details { summary, open: attr(node, "open").is_some(), blocks: inner_blocks });
        }
        "hr" => {
            out.push(Block::Rule);
        }
        _ => {
            blocks(node, ctx, depth, out);
        }
    }
}

fn media_scheme(media: &str) -> Option<bool> {
    let lower = media.to_ascii_lowercase();
    let rest = lower.split_once("prefers-color-scheme")?.1.trim_start();
    let val = rest.strip_prefix(':')?.trim_start();
    if val.starts_with("dark") {
        Some(true)
    } else if val.starts_with("light") {
        Some(false)
    } else {
        None
    }
}

fn first_srcset_url(srcset: &str) -> Option<String> {
    srcset.split(',').find_map(|part| part.split_whitespace().next().filter(|s| !s.is_empty())).map(str::to_string)
}

fn picture_sources(root: &Handle) -> (Option<String>, Option<String>) {
    let (mut dark, mut light) = (None, None);
    let mut stack = vec![root.clone()];
    while let Some(node) = stack.pop() {
        if tag_name(&node).as_deref() == Some("source")
            && let Some(media) = attr(&node, "media")
            && let Some(is_dark) = media_scheme(&media)
            && let Some(url) = attr(&node, "srcset").and_then(|s| first_srcset_url(&s))
        {
            if is_dark && dark.is_none() {
                dark = Some(url);
            } else if !is_dark && light.is_none() {
                light = Some(url);
            }
        }
        let children = node.children.borrow();
        for child in children.iter().rev() {
            stack.push(child.clone());
        }
    }
    (dark, light)
}

fn theme_only(url: &str) -> Option<bool> {
    if url.ends_with("#gh-dark-mode-only") {
        Some(true)
    } else if url.ends_with("#gh-light-mode-only") {
        Some(false)
    } else {
        None
    }
}

fn build_image(node: &Handle, ctx: &Ctx) -> Image {
    let parse_dim = |name: &str| {
        attr(node, name)
            .and_then(|v| v.trim().trim_end_matches("px").parse::<f32>().ok())
            .filter(|n| n.is_finite() && *n > 0.0 && *n <= 100_000.0)
    };
    let src = attr(node, "src").unwrap_or_default();
    let alt = attr(node, "alt").unwrap_or_default();
    let canonical = attr(node, "data-canonical-src").filter(|s| !s.is_empty());
    let link = match (&ctx.style.link, canonical) {
        (Some(href), Some(canon)) if href == &src || href.contains("camo.githubusercontent.com") => Some(canon),
        (Some(href), _) => Some(href.clone()),
        (None, _) => None,
    };
    let align = attr(node, "align").and_then(|v| parse_align(&v));
    let only = theme_only(&src)
        .or_else(|| ctx.style.link.as_deref().and_then(theme_only))
        .or_else(|| link.as_deref().and_then(theme_only));
    Image {
        src,
        alt,
        width: parse_dim("width"),
        height: parse_dim("height"),
        link,
        align,
        dark: None,
        light: None,
        only,
    }
}

fn video_url(node: &Handle) -> Option<String> {
    if let Some(src) = attr(node, "src").filter(|s| !s.is_empty()) {
        return Some(src);
    }
    for child in node.children.borrow().iter() {
        if tag_name(child).as_deref() == Some("source")
            && let Some(src) = attr(child, "src").filter(|s| !s.is_empty())
        {
            return Some(src);
        }
    }
    None
}

fn emit_video_para(url: Option<String>, ctx: &Ctx, out: &mut Vec<Block>) {
    if let Some(source) = url {
        out.push(Block::Embed { kind: "video".into(), source });
    } else {
        out.push(Block::Para {
            text: vec![Inline::Text(Span { text: "Video".into(), style: Style::default() })],
            align: ctx.align,
        });
    }
}

fn code_child_lang(pre: &Handle) -> Option<String> {
    for child in pre.children.borrow().iter() {
        if tag_name(child).as_deref() == Some("code") {
            let classes = class_list(child);
            if let Some(lang) = classes.split_whitespace().find_map(|c| c.strip_prefix("language-")) {
                return Some(lang.to_string());
            }
        }
    }
    None
}

fn extract_code_spans(node: &Handle, depth: usize) -> Vec<Span> {
    let code_ctx = Ctx { style: Style::default(), align: Align::Left, pre: true, ..Ctx::default() };
    let mut para = Vec::new();
    let mut extra = Vec::new();
    walk_children(node, &code_ctx, depth, &mut para, &mut extra);
    let mut spans = Vec::new();
    for item in para {
        if let Inline::Text(mut span) = item {
            span.style.code = false;
            push_span_merged(span, &mut spans);
        }
    }
    spans
}

fn push_span_merged(span: Span, out: &mut Vec<Span>) {
    if span.text.is_empty() {
        return;
    }
    if let Some(last) = out.last_mut()
        && last.style == span.style
    {
        last.text.push_str(&span.text);
    } else {
        out.push(span);
    }
}

/// GitHub draws a suggestion as a table with the old lines in red, then the new ones in green.
fn suggested_change(node: &Handle, depth: usize) -> Block {
    let (mut removed, mut added) = (vec![], vec![]);
    let mut stack = vec![node.clone()];
    while let Some(node) = stack.pop() {
        let classes = class_list(&node);
        if !has_class(&classes, "blob-code-inner") {
            stack.extend(node.children.borrow().iter().rev().cloned());
            continue;
        }
        let mut line = extract_code_spans(&node, depth);
        if let Some(last) = line.last_mut() {
            last.text.truncate(last.text.trim_end_matches(['\n', '\r']).len());
        }
        if has_class(&classes, "blob-code-deletion") { removed.push(line) } else { added.push(line) }
    }
    if removed.is_empty() && added.is_empty() {
        let text = extract_code_spans(&find_tag(node, "pre").unwrap_or_else(|| node.clone()), depth);
        return Block::Code { lang: Some("suggestion".into()), text };
    }
    Block::Suggestion { removed, added }
}

/// Find a task-list checkbox `<input type="checkbox">` belonging directly to `li`
/// (not inside a nested list or blockquote).
fn task_checkbox_state(li: &Handle) -> Option<bool> {
    let mut stack: Vec<Handle> = li.children.borrow().iter().rev().cloned().collect();
    while let Some(node) = stack.pop() {
        let Some(tag) = tag_name(&node) else { continue };
        match tag.as_str() {
            "input" => {
                if attr(&node, "type").is_some_and(|t| t.eq_ignore_ascii_case("checkbox")) {
                    return Some(attr(&node, "checked").is_some());
                }
            }
            "ul" | "ol" | "li" | "blockquote" | "table" => {}
            _ => {
                let children = node.children.borrow();
                for child in children.iter().rev() {
                    stack.push(child.clone());
                }
            }
        }
    }
    None
}

fn collect_table_rows(node: &Handle, ctx: &Ctx, depth: usize, rows: &mut Vec<Vec<Cell>>) {
    for child in node.children.borrow().iter() {
        let Some(tag) = tag_name(child) else { continue };
        match tag.as_str() {
            "tr" => {
                let mut row = Vec::new();
                for cell_node in child.children.borrow().iter() {
                    let Some(cell_tag) = tag_name(cell_node) else { continue };
                    let header = match cell_tag.as_str() {
                        "th" => true,
                        "td" => false,
                        _ => continue,
                    };
                    let align = element_align(cell_node).unwrap_or(Align::Left);
                    let mut cell_ctx = ctx.clone();
                    cell_ctx.align = align;
                    let mut cell_blocks = Vec::new();
                    blocks(cell_node, &cell_ctx, depth + 1, &mut cell_blocks);
                    row.push(Cell { header, align, blocks: cell_blocks });
                }
                if !row.is_empty() {
                    rows.push(row);
                }
            }
            "thead" | "tbody" | "tfoot" => {
                collect_table_rows(child, ctx, depth, rows);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain_span(text: &str) -> Inline {
        Inline::Text(Span { text: text.to_string(), style: Style::default() })
    }

    #[test]
    fn empty_input() {
        assert_eq!(parse(""), Vec::<Block>::new());
        assert_eq!(parse("   \n\t  "), Vec::<Block>::new());
    }

    #[test]
    fn plain_text_without_tags() {
        assert_eq!(
            parse("hello world"),
            vec![Block::Para { text: vec![plain_span("hello world")], align: Align::Left }]
        );
    }

    #[test]
    fn whitespace_collapsing_across_elements() {
        let html = "<p>   hello   <b>  world  </b>  <i>  foo </i>   bar   </p>";
        let blocks = parse(html);
        assert_eq!(
            blocks,
            vec![Block::Para {
                text: vec![
                    plain_span("hello "),
                    Inline::Text(Span { text: "world ".into(), style: Style { bold: true, ..Style::default() } }),
                    Inline::Text(Span { text: "foo ".into(), style: Style { italic: true, ..Style::default() } }),
                    plain_span("bar"),
                ],
                align: Align::Left,
            }]
        );
    }

    #[test]
    fn merged_adjacent_spans_with_equal_style() {
        let html = "<p><span>hello</span> <span>world</span><b>a</b><b>b</b></p>";
        let blocks = parse(html);
        assert_eq!(
            blocks,
            vec![Block::Para {
                text: vec![
                    plain_span("hello world"),
                    Inline::Text(Span { text: "ab".into(), style: Style { bold: true, ..Style::default() } }),
                ],
                align: Align::Left,
            }]
        );
    }

    #[test]
    fn nested_lists_with_tasks() {
        let html = r#"
            <ul class="contains-task-list">
                <li class="task-list-item">
                    <input type="checkbox" disabled="" class="task-list-item-checkbox" checked=""> Done item
                    <ol start="3">
                        <li class="task-list-item">
                            <input type="checkbox" disabled="" class="task-list-item-checkbox"> Open subitem
                        </li>
                    </ol>
                </li>
                <li>Plain item</li>
            </ul>
        "#;
        let blocks = parse(html);
        assert_eq!(
            blocks,
            vec![Block::List {
                start: None,
                items: vec![
                    ListItem {
                        task: Some(true),
                        anchor: None,
                        blocks: vec![
                            Block::Para { text: vec![plain_span("Done item")], align: Align::Left },
                            Block::List {
                                start: Some(3),
                                items: vec![ListItem {
                                    task: Some(false),
                                    anchor: None,
                                    blocks: vec![Block::Para {
                                        text: vec![plain_span("Open subitem")],
                                        align: Align::Left,
                                    }],
                                }],
                            },
                        ],
                    },
                    ListItem {
                        task: None,
                        anchor: None,
                        blocks: vec![Block::Para { text: vec![plain_span("Plain item")], align: Align::Left }],
                    },
                ],
            }]
        );
    }

    #[test]
    fn table_with_alignment_and_header() {
        let html = r#"
            <table>
                <thead>
                    <tr>
                        <th align="left">Name</th>
                        <th align="center">Count</th>
                        <th align="right">Size</th>
                    </tr>
                </thead>
                <tbody>
                    <tr>
                        <td>alpha</td>
                        <td align="center">42</td>
                        <td style="text-align: right">10 KB</td>
                    </tr>
                </tbody>
            </table>
        "#;
        let blocks = parse(html);
        assert_eq!(
            blocks,
            vec![Block::Table {
                rows: vec![
                    vec![
                        Cell {
                            header: true,
                            align: Align::Left,
                            blocks: vec![Block::Para { text: vec![plain_span("Name")], align: Align::Left }],
                        },
                        Cell {
                            header: true,
                            align: Align::Center,
                            blocks: vec![Block::Para { text: vec![plain_span("Count")], align: Align::Center }],
                        },
                        Cell {
                            header: true,
                            align: Align::Right,
                            blocks: vec![Block::Para { text: vec![plain_span("Size")], align: Align::Right }],
                        },
                    ],
                    vec![
                        Cell {
                            header: false,
                            align: Align::Left,
                            blocks: vec![Block::Para { text: vec![plain_span("alpha")], align: Align::Left }],
                        },
                        Cell {
                            header: false,
                            align: Align::Center,
                            blocks: vec![Block::Para { text: vec![plain_span("42")], align: Align::Center }],
                        },
                        Cell {
                            header: false,
                            align: Align::Right,
                            blocks: vec![Block::Para { text: vec![plain_span("10 KB")], align: Align::Right }],
                        },
                    ],
                ],
            }]
        );
    }

    #[test]
    fn details_element() {
        let html = "<details open><summary>More <b>info</b></summary><p>Hidden body</p></details>";
        let blocks = parse(html);
        assert_eq!(
            blocks,
            vec![Block::Details {
                summary: vec![
                    plain_span("More "),
                    Inline::Text(Span { text: "info".into(), style: Style { bold: true, ..Style::default() } }),
                ],
                open: true,
                blocks: vec![Block::Para { text: vec![plain_span("Hidden body")], align: Align::Left }],
            }]
        );
    }

    #[test]
    fn alert_without_title_paragraph() {
        let html = r#"
            <div class="markdown-alert markdown-alert-warning">
                <p class="markdown-alert-title"><svg></svg>Warning</p>
                <p>Be careful here.</p>
            </div>
        "#;
        let blocks = parse(html);
        assert_eq!(
            blocks,
            vec![Block::Alert {
                kind: AlertKind::Warning,
                blocks: vec![Block::Para { text: vec![plain_span("Be careful here.")], align: Align::Left }],
            }]
        );
    }

    #[test]
    fn code_with_pl_classes_and_lang() {
        let html = r#"
            <div class="highlight highlight-source-rust">
                <pre><span class="pl-k">let</span> <span class="pl-smi">s</span> = <span class="pl-s">"hi <span class="pl-s1"><span class="pl-v">x</span></span>"</span>; <span class="pl-c">// note</span></pre>
                <div class="zeroclipboard-container"><clipboard-copy>Copy</clipboard-copy></div>
            </div>
        "#;
        let blocks = parse(html);
        let syn = |text: &str, syntax: Option<Syntax>| Span {
            text: text.to_string(),
            style: Style { syntax, ..Style::default() },
        };
        assert_eq!(
            blocks,
            vec![Block::Code {
                lang: Some("rust".into()),
                text: vec![
                    syn("let", Some(Syntax::Keyword)),
                    syn(" ", None),
                    syn("s", Some(Syntax::StorageImport)),
                    syn(" = ", None),
                    syn("\"hi ", Some(Syntax::String)),
                    syn("x", Some(Syntax::Variable)),
                    syn("\"", Some(Syntax::String)),
                    syn("; ", None),
                    syn("// note", Some(Syntax::Comment)),
                ],
            }]
        );
    }

    #[test]
    fn code_pl_s_pl_s1_and_suggested_change() {
        let html = r#"<pre lang="suggestion"><span class="pl-s">"a <span class="pl-s1">b</span>"</span></pre>"#;
        let blocks = parse(html);
        assert_eq!(
            blocks,
            vec![Block::Code {
                lang: Some("suggestion".into()),
                text: vec![
                    Span { text: "\"a ".into(), style: Style { syntax: Some(Syntax::String), ..Style::default() } },
                    Span { text: "b".into(), style: Style { syntax: Some(Syntax::StorageImport), ..Style::default() } },
                    Span { text: "\"".into(), style: Style { syntax: Some(Syntax::String), ..Style::default() } },
                ],
            }]
        );
    }

    #[test]
    fn suggested_change_keeps_old_and_new_apart() {
        let html = r#"<div class="my-2 js-suggested-changes-blob"><div>Suggested change</div><table><tbody>
            <tr><td class="blob-num" data-line-number="4"></td><td class="blob-code-inner blob-code-deletion">  a<span class="pl-kos">;</span></td></tr>
            <tr><td class="blob-num"></td><td class="blob-code-inner blob-code-addition">  b
</td></tr>
            <tr><td class="blob-num"></td><td class="blob-code-inner blob-code-addition">
</td></tr></tbody></table></div>"#;
        let [Block::Suggestion { removed, added }] = &parse(html)[..] else { panic!() };
        let text = |lines: &[Vec<Span>]| -> Vec<String> {
            lines.iter().map(|line| line.iter().map(|s| s.text.as_str()).collect()).collect()
        };
        assert_eq!(text(removed), ["  a;"]);
        assert_eq!(text(added), ["  b", ""]);
    }

    #[test]
    fn mention_and_relative_links() {
        let html = r##"<p>cc <a class="user-mention" href="https://github.com/octocat">@octocat</a> see <a href="#section">here</a> and <a href="docs/readme.md">docs</a></p>"##;
        let blocks = parse(html);
        assert_eq!(
            blocks,
            vec![Block::Para {
                text: vec![
                    plain_span("cc "),
                    Inline::Text(Span {
                        text: "@octocat".into(),
                        style: Style {
                            link: Some("https://github.com/octocat".into()),
                            mention: true,
                            ..Style::default()
                        },
                    }),
                    plain_span(" see "),
                    Inline::Text(Span {
                        text: "here".into(),
                        style: Style { link: Some("#section".into()), ..Style::default() },
                    }),
                    plain_span(" and "),
                    Inline::Text(Span {
                        text: "docs".into(),
                        style: Style { link: Some("docs/readme.md".into()), ..Style::default() },
                    }),
                ],
                align: Align::Left,
            }]
        );
    }

    #[test]
    fn links_and_pictures_of_a_file_get_full_addresses() {
        let html =
            r##"<p><a href="docs/a.md">a</a> <a href="#b">b</a></p><p><a href="./x.png"><img src="./x.png"></a></p>"##;
        let blocks = parse_at(html, Some(&FilePlace::new("acme/rocket", "main", "README.md")));
        let Block::Para { text, .. } = &blocks[0] else { panic!("{blocks:?}") };
        let links = text
            .iter()
            .filter_map(|part| if let Inline::Text(span) = part { span.style.link.as_deref() } else { None });
        let links: Vec<_> = links.collect();
        assert_eq!(links, ["https://github.com/acme/rocket/blob/main/docs/a.md", "#b"]);
        let Block::Para { text, .. } = &blocks[1] else { panic!("{blocks:?}") };
        let [Inline::Image(image)] = &text[..] else { panic!("{text:?}") };
        assert_eq!(image.src, "https://github.com/acme/rocket/raw/main/x.png");
        assert_eq!(image.link.as_deref(), Some("https://github.com/acme/rocket/blob/main/x.png"));
    }

    #[test]
    fn image_with_size_align_and_canonical_link() {
        let html = r#"<p><a href="https://camo.githubusercontent.com/abc"><img src="https://camo.githubusercontent.com/abc" data-canonical-src="https://example.com/pic.png" alt="Logo" width="120px" height="60" align="right"></a></p>"#;
        let blocks = parse(html);
        assert_eq!(
            blocks,
            vec![Block::Para {
                text: vec![Inline::Image(Image {
                    src: "https://camo.githubusercontent.com/abc".into(),
                    alt: "Logo".into(),
                    width: Some(120.0),
                    height: Some(60.0),
                    link: Some("https://example.com/pic.png".into()),
                    align: Some(Align::Right),
                    ..Image::default()
                })],
                align: Align::Left,
            }]
        );
    }

    #[test]
    fn picture_uses_its_img() {
        let html = r#"<p><picture><source media="(prefers-color-scheme: dark)" srcset="dark.png"><img src="light.png" alt="Diagram"></picture></p>"#;
        let blocks = parse(html);
        assert_eq!(
            blocks,
            vec![Block::Para {
                text: vec![Inline::Image(Image {
                    src: "light.png".into(),
                    alt: "Diagram".into(),
                    dark: Some("dark.png".into()),
                    ..Image::default()
                })],
                align: Align::Left,
            }]
        );
    }

    #[test]
    fn footnotes_become_rule_and_small_list() {
        let html = r#"
            <section data-footnotes="" class="footnotes">
                <h2 id="footnote-label" class="sr-only">Footnotes</h2>
                <ol>
                    <li id="user-content-fn-1"><p>First note.</p></li>
                </ol>
            </section>
        "#;
        let blocks = parse(html);
        assert_eq!(
            blocks,
            vec![
                Block::Rule,
                Block::List {
                    start: Some(1),
                    items: vec![ListItem {
                        task: None,
                        anchor: Some("fn-1".into()),
                        blocks: vec![Block::Para {
                            text: vec![Inline::Text(Span {
                                text: "First note.".into(),
                                style: Style { small: true, ..Style::default() },
                            })],
                            align: Align::Left,
                        }],
                    }],
                },
            ]
        );
    }

    #[test]
    fn embeds_and_inline_math() {
        let html = r#"
            <section data-type="mermaid" class="render-needs-enrichment"><pre>graph TD; A-->B;</pre></section>
            <pre lang="mermaid">graph LR; C-->D;</pre>
            <math-renderer>$$x^2$$</math-renderer>
            <p>Inline <math-renderer>$y^2$</math-renderer> math</p>
        "#;
        let blocks = parse(html);
        assert_eq!(
            blocks,
            vec![
                Block::Embed { kind: "mermaid".into(), source: "graph TD; A-->B;".into() },
                Block::Embed { kind: "mermaid".into(), source: "graph LR; C-->D;".into() },
                Block::Embed { kind: "math".into(), source: "$$x^2$$".into() },
                Block::Para {
                    text: vec![
                        plain_span("Inline "),
                        Inline::Text(Span {
                            text: "$y^2$".into(),
                            style: Style { code: true, math: true, ..Style::default() },
                        }),
                        plain_span(" math"),
                    ],
                    align: Align::Left,
                },
            ]
        );
    }

    #[test]
    fn heading_anchor_and_skipped_elements() {
        let html = r##"
            <div class="markdown-heading">
                <h2 class="heading-element">Hello <g-emoji>🚀</g-emoji></h2>
                <a id="user-content-hello" class="anchor" href="#hello"><svg></svg></a>
            </div>
            <script>alert(1)</script><style>.x{}</style><template>hidden</template>
        "##;
        let blocks = parse(html);
        assert_eq!(
            blocks,
            vec![Block::Heading {
                level: 2,
                text: vec![plain_span("Hello 🚀")],
                align: Align::Left,
                anchor: Some("hello".into()),
            }]
        );
    }

    #[test]
    fn video_and_user_attachment_video() {
        let html = r#"
            <a href="https://github.com/user-attachments/assets/demo.mp4"><video src="https://example.com/raw"></video></a>
            <video src="https://github.com/user-attachments/assets/7f3b8c9d-1234"></video>
            <video></video>
        "#;
        let blocks = parse(html);
        assert_eq!(
            blocks,
            vec![
                Block::Embed {
                    kind: "video".into(),
                    source: "https://github.com/user-attachments/assets/demo.mp4".into(),
                },
                Block::Embed {
                    kind: "video".into(),
                    source: "https://github.com/user-attachments/assets/7f3b8c9d-1234".into(),
                },
                Block::Para { text: vec![plain_span("Video")], align: Align::Left },
            ]
        );
    }

    #[test]
    fn headings_without_a_name_are_found_by_their_text() {
        let blocks = parse("<h2>What's new?</h2><p>a</p><h2>Step <code>x_1</code> two</h2><h2>What's new?</h2>");
        assert_eq!(place_of(&blocks, "whats-new"), Some(0));
        assert_eq!(place_of(&blocks, "step-x_1-two"), Some(2));
        assert_eq!(place_of(&blocks, "whats-new-1"), Some(3));
        assert_eq!(place_of(&blocks, "gone"), None);
    }

    #[test]
    fn footnote_refs_anchors_and_place_of() {
        let html = r##"
            <div class="markdown-heading">
                <h2>Intro</h2>
                <a id="user-content-intro" class="anchor" href="#intro"></a>
            </div>
            <p>Claim<sup><a href="#user-content-fn-1-abc" id="user-content-fnref-1-abc" data-footnote-ref aria-describedby="footnote-label">1</a></sup></p>
            <blockquote><p>Nested<sup><a href="#user-content-fn-2-abc" id="user-content-fnref-2-abc" data-footnote-ref>2</a></sup></p></blockquote>
            <div class="markdown-alert markdown-alert-note"><p>Alert<sup><a href="#user-content-fn-1-abc" id="user-content-fnref-3" data-footnote-ref>3</a></sup></p></div>
            <details><summary>Sum</summary><p>Det<sup><a href="#user-content-fn-1-abc" id="user-content-fnref-4" data-footnote-ref>4</a></sup></p></details>
            <table><tbody><tr><td>Cell<sup><a href="#user-content-fn-1-abc" id="user-content-fnref-5" data-footnote-ref>5</a></sup></td></tr></tbody></table>
            <section data-footnotes class="footnotes">
                <h2 id="footnote-label" class="sr-only">Footnotes</h2>
                <ol>
                    <li id="user-content-fn-1-abc"><p>Text <a href="#user-content-fnref-1-abc" data-footnote-backref class="data-footnote-backref"><g-emoji>↩</g-emoji></a></p></li>
                    <li id="user-content-fn-2-abc"><p>Second</p></li>
                </ol>
            </section>
        "##;
        let blocks = parse(html);
        assert_eq!(place_of(&blocks, "intro"), Some(0));
        assert_eq!(place_of(&blocks, "fnref-1-abc"), Some(1));
        assert_eq!(place_of(&blocks, "fnref-2-abc"), Some(2));
        assert_eq!(place_of(&blocks, "fnref-3"), Some(3));
        assert_eq!(place_of(&blocks, "fnref-4"), Some(4));
        assert_eq!(place_of(&blocks, "fnref-5"), Some(5));
        assert_eq!(place_of(&blocks, "fn-1-abc"), Some(7));
        assert_eq!(place_of(&blocks, "fn-2-abc"), Some(7));
        assert_eq!(place_of(&blocks, "missing"), None);

        let Block::Para { text, .. } = &blocks[1] else { panic!() };
        assert_eq!(
            text[1],
            Inline::Text(Span {
                text: "1".into(),
                style: Style {
                    sup: true,
                    link: Some("#fn-1-abc".into()),
                    anchor: Some("fnref-1-abc".into()),
                    ..Style::default()
                },
            })
        );
        let Block::List { items, .. } = &blocks[7] else { panic!() };
        let Block::Para { text: note, .. } = &items[0].blocks[0] else { panic!() };
        assert_eq!(
            note[1],
            Inline::Text(Span {
                text: "↩".into(),
                style: Style { small: true, link: Some("#fnref-1-abc".into()), ..Style::default() },
            })
        );
    }

    #[test]
    fn themed_pictures_and_theme_only_fragments() {
        let html = r#"
            <p><themed-picture><picture>
                <source media="(prefers-color-scheme: dark)" srcset="dark1.png 1x, dark2.png 2x">
                <source media="(prefers-color-scheme: light)" srcset="light1.png 1x, light2.png 2x">
                <img src="fallback.png" alt="Logo">
            </picture></themed-picture></p>
            <p><img src="a.png#gh-dark-mode-only"><a href="b.png#gh-light-mode-only"><img src="b.png"></a></p>
        "#;
        let blocks = parse(html);
        let Block::Para { text: first, .. } = &blocks[0] else { panic!() };
        let Inline::Image(pic) = &first[0] else { panic!() };
        assert_eq!(pic.dark.as_deref(), Some("dark1.png"));
        assert_eq!(pic.light.as_deref(), Some("light1.png"));
        assert_eq!(pic.address(true), "dark1.png");
        assert_eq!(pic.address(false), "light1.png");

        let fallback = Image { src: "fallback.png".into(), ..Image::default() };
        assert_eq!(fallback.address(true), "fallback.png");
        assert_eq!(fallback.address(false), "fallback.png");

        let Block::Para { text: second, .. } = &blocks[1] else { panic!() };
        let Inline::Image(dark_only) = &second[0] else { panic!() };
        let Inline::Image(light_only) = &second[1] else { panic!() };
        assert_eq!(dark_only.only, Some(true));
        assert_eq!(light_only.only, Some(false));
    }

    #[test]
    fn deeply_nested_divs_do_not_overflow_stack() {
        let mut html = String::with_capacity(5_000 * 11 + 10);
        for _ in 0..5_000 {
            html.push_str("<div>");
        }
        html.push_str("deep text");
        for _ in 0..5_000 {
            html.push_str("</div>");
        }
        let blocks = parse(&html);
        assert_eq!(blocks, vec![Block::Para { text: vec![plain_span("deep text")], align: Align::Left }]);
    }

    #[test]
    fn random_html_never_panics_or_hangs() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut state = 0x517c_c1b7_2722_0a95_u64;
            let mut next = || {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state
            };
            let pieces = [
                "<p>",
                "</p>",
                "<div>",
                "</div>",
                "<div class=\"markdown-alert markdown-alert-note\">",
                "<pre lang=\"rust\"><code>",
                "</code></pre>",
                "<table><tr><td>",
                "</td></tr></table>",
                "<details open><summary>",
                "</summary></details>",
                "<ul><li>",
                "<ol start=\"999999999999\"><li>",
                "<input type=\"checkbox\" checked>",
                "<blockquote>",
                "</blockquote>",
                "<h1>",
                "</h1>",
                "<a href=\"../a.md#x\" class=\"user-mention\">",
                "</a>",
                "<hr>",
                "<br>",
                "<img src=\"a.png\" width=\"99999999\" height=\"-5\" srcset=\"a.png 2x, b.png\">",
                "<picture><source media=\"(prefers-color-scheme: dark)\" srcset=\"d.png\"></picture>",
                "<span class=\"pl-k\">",
                "</span>",
                "<math>",
                "</math>",
                "<!--",
                "-->",
                "<script>x</script>",
                "<svg>",
                "</svg>",
                "<",
                ">",
                "</",
                "&amp;",
                "&lt;",
                "&#x10ffff;",
                "&#999999999;",
                "&bogus",
                "&#;",
                "&",
                "é",
                "ß",
                "日本語",
                "🚀",
                "\u{feff}",
                "a\u{0301}",
                " ",
                "\n",
                "\"",
                "'",
                "=",
            ];
            let place = FilePlace::new("acme/rocket", "main", "docs/readme.md");
            let mut buf = String::new();
            for i in 0..250 {
                buf.clear();
                let count = (next() % 60) as usize + 1;
                for _ in 0..count {
                    buf.push_str(pieces[(next() as usize) % pieces.len()]);
                }
                if i % 50 == 0 {
                    for _ in 0..400 {
                        buf.push_str("<div><blockquote>");
                    }
                    buf.push_str("é🚀");
                    for _ in 0..400 {
                        buf.push_str("</blockquote></div>");
                    }
                }
                if i % 80 == 1 {
                    buf.push_str(&"é🚀a".repeat(2_000));
                }
                let blocks = parse(&buf);
                let _ = place_of(&blocks, "a");
                let _ = parse_at(&buf, Some(&place));
            }
            let _ = tx.send(());
        });
        rx.recv_timeout(std::time::Duration::from_secs(4)).expect("html random run timed out or panicked");
    }
}
