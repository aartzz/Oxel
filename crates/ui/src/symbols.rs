//! The names that a file defines: functions, types, headings.
//!
//! Each language has a query in `symbols/`, based on the `tags.scm` files of the tree-sitter grammars
//! (MIT). A pattern marks the whole definition as `@definition.KIND` and what it's called as `@name`.

use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, LazyLock, Mutex},
};

use gpui_kit::component::highlighter::LanguageRegistry;
use tree_sitter::{Parser, Query, QueryCursor, StreamingIterator};

mod queries;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SymbolKind {
    Class,
    Constant,
    Enum,
    Field,
    Function,
    Heading,
    Interface,
    Macro,
    Method,
    Module,
    Struct,
    Type,
}

impl SymbolKind {
    fn from_capture(name: &str) -> Option<Self> {
        Some(match name.strip_prefix("definition.")? {
            "class" => Self::Class,
            "constant" => Self::Constant,
            "enum" => Self::Enum,
            "field" => Self::Field,
            "function" => Self::Function,
            "heading" => Self::Heading,
            "interface" => Self::Interface,
            "macro" => Self::Macro,
            "method" => Self::Method,
            "module" => Self::Module,
            "struct" => Self::Struct,
            "type" => Self::Type,
            _ => return None,
        })
    }

    /// The word that github.com puts beside the name.
    pub fn word(self) -> &'static str {
        match self {
            Self::Class => "class",
            Self::Constant => "const",
            Self::Enum => "enum",
            Self::Field => "field",
            Self::Function => "func",
            Self::Heading => "",
            Self::Interface => "interface",
            Self::Macro => "macro",
            Self::Method => "method",
            Self::Module => "mod",
            Self::Struct => "struct",
            Self::Type => "type",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    /// The line of the name, counted from 0.
    pub line: usize,
    /// All lines of the definition, counted from 0.
    pub lines: Range<usize>,
    /// How many other definitions it's inside of.
    pub depth: usize,
}

/// Parsing takes too long above this size.
const TOO_BIG: usize = 2_000_000;

/// Compiling a query takes a few milliseconds, so each one is kept.
fn query(language: &str) -> Option<(tree_sitter::Language, Arc<Query>)> {
    type Kept = HashMap<String, Option<(tree_sitter::Language, Arc<Query>)>>;
    static KEPT: LazyLock<Mutex<Kept>> = LazyLock::new(Mutex::default);
    let source = queries::source(language)?;
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let made = kept.entry(language.to_string()).or_insert_with(|| {
        let grammar = LanguageRegistry::singleton().language(language)?.language?;
        let query = Query::new(&grammar, source).ok()?;
        Some((grammar, Arc::new(query)))
    });
    made.clone()
}

/// Whether symbols can be found in this language at all.
pub fn has_symbols(language: &str) -> bool {
    queries::source(language).is_some()
}

/// The symbols of a file, from top to bottom. Takes a while: call it off the main thread.
pub fn symbols(language: &str, text: &str) -> Vec<Symbol> {
    if text.len() > TOO_BIG {
        return vec![];
    }
    let Some((grammar, query)) = query(language) else { return vec![] };
    let mut parser = Parser::new();
    if parser.set_language(&grammar).is_err() {
        return vec![];
    }
    let Some(tree) = parser.parse(text, None) else { return vec![] };
    let captures = query.capture_names();
    // By where the name is, because several patterns can match one definition. The first pattern wins.
    let mut found: HashMap<usize, (usize, Range<usize>, Symbol)> = HashMap::new();
    let mut cursor = QueryCursor::new();
    cursor.set_match_limit(10_000);
    let mut matches = cursor.matches(&query, tree.root_node(), text.as_bytes());
    while let Some(one) = matches.next() {
        let mut name = None;
        let mut definition = None;
        for capture in one.captures() {
            let called = captures[capture.index as usize];
            if called == "name" {
                name = Some(capture.node);
            } else if let Some(kind) = SymbolKind::from_capture(called) {
                definition = Some((capture.node, kind));
            }
        }
        let (Some(name), Some((node, kind))) = (name, definition) else { continue };
        let Some(called) = text.get(name.byte_range()) else { continue };
        let called = called.split_whitespace().collect::<Vec<_>>().join(" ");
        if called.is_empty() {
            continue;
        }
        let (from, to) = (node.start_position().row, node.end_position());
        // A node that ends at the start of a line doesn't reach into it.
        let end = if to.column == 0 && to.row > from { to.row } else { to.row + 1 };
        let line = name.start_position().row;
        let symbol = Symbol { name: called, kind, line, lines: from..end, depth: 0 };
        let better = found.get(&name.start_byte()).is_none_or(|(pattern, ..)| one.pattern_index < *pattern);
        if better {
            found.insert(name.start_byte(), (one.pattern_index, node.byte_range(), symbol));
        }
    }
    let mut found: Vec<_> = found.into_values().map(|(_, bytes, symbol)| (bytes, symbol)).collect();
    found.sort_by_key(|(bytes, symbol)| (bytes.start, std::cmp::Reverse(bytes.end), symbol.line));
    if language == "markdown" {
        return nested_headings(text, found);
    }
    let mut around: Vec<usize> = vec![];
    let mut out = Vec::with_capacity(found.len());
    for (bytes, mut symbol) in found {
        while around.last().is_some_and(|end| *end <= bytes.start) {
            around.pop();
        }
        symbol.depth = around.len();
        around.push(bytes.end);
        out.push(symbol);
    }
    out
}

/// A heading goes on until the next one that is as big. The grammar knows that only for headings with `#`.
fn nested_headings(text: &str, found: Vec<(Range<usize>, Symbol)>) -> Vec<Symbol> {
    let level = |bytes: &Range<usize>| {
        let heading = text.get(bytes.clone()).unwrap_or("").trim();
        match heading.bytes().take_while(|b| *b == b'#').count() {
            0 => 2 - usize::from(heading.ends_with('=')),
            hashes => hashes,
        }
    };
    let levels: Vec<usize> = found.iter().map(|(bytes, _)| level(bytes)).collect();
    let starts: Vec<usize> = found.iter().map(|(_, symbol)| symbol.lines.start).collect();
    let last = text.lines().count();
    let mut around: Vec<usize> = vec![];
    let nested = found.into_iter().enumerate().map(|(i, (_, mut symbol))| {
        around.retain(|outer| *outer < levels[i]);
        symbol.depth = around.len();
        around.push(levels[i]);
        let next = (i + 1..levels.len()).find(|next| levels[*next] <= levels[i]);
        symbol.lines.end = next.map_or(last, |next| starts[next]);
        symbol
    });
    nested.collect()
}

/// The symbols that a line is inside of, from the outside in. `symbols` as [`symbols`] gives them.
pub fn symbols_around(symbols: &[Symbol], line: usize) -> Vec<usize> {
    let before = symbols.partition_point(|s| s.lines.start <= line);
    (0..before).filter(|i| symbols[*i].lines.contains(&line)).collect()
}

#[cfg(test)]
mod tests;
