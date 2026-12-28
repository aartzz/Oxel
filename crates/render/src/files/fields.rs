//! JSON, YAML, TOML and XML by their lines: which field a line is about, and which lines it holds.

use std::collections::HashMap;

/// Longer files have neither.
const LONGEST: usize = 4 << 20;
/// Deeper ones aren't followed.
const DEEPEST: usize = 200;
/// Longest field path kept for one line.
const MAX_PATH: usize = 512;
/// Total bytes of path strings kept across all lines of one file.
const MAX_PATH_BYTES: usize = 16 << 20;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fields {
    /// The place of every line, such as `jobs.build.steps[2].run`. Empty at the top.
    pub paths: Vec<String>,
    /// The last line inside the one that opens it, counted from 0.
    pub ends: HashMap<usize, usize>,
}

#[derive(Debug, Clone, PartialEq)]
enum Step {
    Key(String),
    Item(usize),
}

fn cap_path(mut out: String) -> String {
    if out.len() > MAX_PATH {
        out.truncate(out.floor_char_boundary(MAX_PATH));
    }
    out
}

fn show<'a>(steps: impl IntoIterator<Item = &'a Step>) -> String {
    let mut out = String::new();
    for step in steps {
        if out.len() >= MAX_PATH {
            break;
        }
        match step {
            Step::Item(i) => out.push_str(&format!("[{i}]")),
            Step::Key(key) => {
                if !out.is_empty() {
                    out.push('.');
                }
                let plain = !key.is_empty() && key.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '$'));
                if plain { out.push_str(key) } else { out.push_str(&format!("{key:?}")) }
            }
        }
    }
    cap_path(out)
}

impl Fields {
    /// `None` if the file is of another kind, too long, or broken.
    pub fn of(path: &str, text: &str) -> Option<Self> {
        if text.len() > LONGEST {
            return None;
        }
        let end = path.rsplit('.').next()?.to_ascii_lowercase();
        let mut fields = match end.as_str() {
            "json" | "jsonc" | "json5" | "webmanifest" | "geojson" | "topojson" => json(text),
            "yml" | "yaml" => yaml(text),
            "toml" => toml(text),
            "xml" | "xsd" | "xsl" | "plist" | "csproj" | "props" | "targets" | "resx" | "xaml" => xml(text)?,
            _ => return None,
        };
        // The same lines that the page shows.
        fields.paths.resize(text.split('\n').count(), String::new());
        Some(fields)
    }

    fn close(&mut self, from: usize, to: usize) {
        if to > from {
            let end = self.ends.entry(from).or_insert(to);
            *end = to.max(*end);
        }
    }

    fn push_path(&mut self, budget: &mut usize, path: String) {
        if *budget + path.len() <= MAX_PATH_BYTES {
            *budget += path.len();
            self.paths.push(path);
        } else {
            self.paths.push(String::new());
        }
    }
}

struct Level {
    /// `None` in an object before its first key.
    step: Option<Step>,
    line: usize,
}

fn json(text: &str) -> Fields {
    let mut fields = Fields::default();
    let mut budget = 0usize;
    let mut stack: Vec<Level> = vec![];
    let mut line = 0;
    // The path of the first thing in this line.
    let mut path: Option<String> = None;
    let place = |stack: &[Level]| show(stack.iter().filter_map(|level| level.step.as_ref()));
    let mut chars = text.char_indices().peekable();
    // The last string, which is a key if a colon follows.
    let mut word: Option<String> = None;
    while let Some((at, c)) = chars.next() {
        match c {
            '\n' => {
                let next = path.take().unwrap_or_else(|| place(&stack));
                fields.push_path(&mut budget, next);
                line += 1;
            }
            '"' | '\'' => {
                let start = at + 1;
                let mut end = text.len();
                while let Some((i, s)) = chars.next() {
                    match s {
                        '\\' => drop(chars.next_if(|(_, c)| *c != '\n')),
                        '\n' => {
                            // It never ends. The line does.
                            let next = path.take().unwrap_or_else(|| place(&stack));
                            fields.push_path(&mut budget, next);
                            line += 1;
                            end = i;
                            break;
                        }
                        _ if s == c => {
                            end = i;
                            break;
                        }
                        _ => {}
                    }
                }
                word = Some(cap_path(text[start..end].to_string()));
                if matches!(stack.last(), Some(Level { step: Some(Step::Item(_)), .. })) {
                    path.get_or_insert_with(|| place(&stack));
                }
            }
            '/' if chars.peek().is_some_and(|(_, c)| *c == '/') => {
                while chars.next_if(|(_, c)| *c != '\n').is_some() {}
            }
            ':' => {
                let key = word.take().map(Step::Key);
                if let Some(level) = stack.last_mut().filter(|level| !matches!(level.step, Some(Step::Item(_)))) {
                    level.step = key;
                    path.get_or_insert_with(|| place(&stack));
                }
            }
            '{' | '[' => {
                if matches!(stack.last(), Some(Level { step: Some(Step::Item(_)), .. })) {
                    path.get_or_insert_with(|| place(&stack));
                }
                if stack.len() < DEEPEST {
                    stack.push(Level { step: (c == '[').then_some(Step::Item(0)), line });
                }
            }
            '}' | ']' => {
                if let Some(level) = stack.pop() {
                    // The bracket that closes stays in sight.
                    fields.close(level.line, line.saturating_sub(1));
                    path.get_or_insert_with(|| place(&stack));
                }
            }
            ',' => {
                if let Some(Level { step: Some(Step::Item(i)), .. }) = stack.last_mut() {
                    path.get_or_insert_with(String::new);
                    *i += 1;
                    if path.as_ref().is_some_and(String::is_empty) {
                        path = None;
                    }
                }
            }
            c if c.is_whitespace() => {}
            c => {
                // A number, `true`, or a key without quotes as JSON5 has it.
                let mut plain = String::from(c);
                while let Some((_, c)) = chars.next_if(|(_, c)| c.is_alphanumeric() || matches!(c, '_' | '$' | '.')) {
                    plain.push(c);
                }
                word = Some(plain);
                if matches!(stack.last(), Some(Level { step: Some(Step::Item(_)), .. })) {
                    path.get_or_insert_with(|| place(&stack));
                }
            }
        }
    }
    let next = path.unwrap_or_else(|| place(&stack));
    fields.push_path(&mut budget, next);
    fields
}

/// The key at the start of a line of YAML, and what comes after its colon.
fn yaml_key(text: &str) -> Option<(String, &str)> {
    let quote = text.chars().next().filter(|c| matches!(c, '"' | '\''));
    if let Some(quote) = quote {
        let end = text[1..].find(quote)? + 1;
        let rest = text[end + 1..].trim_start().strip_prefix(':')?;
        return Some((text[1..end].into(), rest));
    }
    let end =
        text.match_indices(':').map(|(i, _)| i).find(|i| matches!(text.as_bytes().get(i + 1), None | Some(b' ')))?;
    let key = text[..end].trim_end();
    (!key.is_empty() && !key.starts_with(['#', '{', '[', '&', '*', '|', '>'])).then(|| (key.into(), &text[end + 1..]))
}

fn yaml(text: &str) -> Fields {
    struct Open {
        indent: usize,
        step: Step,
        line: usize,
    }
    let mut fields = Fields::default();
    let mut budget = 0usize;
    let mut stack: Vec<Open> = vec![];
    // Lines of a text block that are deeper than this are only text.
    let mut block: Option<usize> = None;
    let mut last = 0;
    for (line, full) in text.split('\n').enumerate() {
        let full = full.trim_end();
        let mut rest = full.trim_start_matches(' ');
        let mut indent = full.len() - rest.len();
        let place = |stack: &[Open]| show(stack.iter().map(|open| &open.step));
        if rest.is_empty() || block.is_some_and(|block| indent > block) || rest.starts_with('#') {
            if !rest.is_empty() && !rest.starts_with('#') {
                last = line;
            }
            fields.push_path(&mut budget, place(&stack));
            continue;
        }
        block = None;
        // An item may stand as deep as the key it belongs to.
        let item = rest == "-" || rest.starts_with("- ");
        let mut next = 0;
        while let Some(open) = stack.last() {
            let same = open.indent == indent;
            if open.indent < indent || same && item && matches!(open.step, Step::Key(_)) {
                break;
            }
            if same
                && item
                && let Step::Item(i) = open.step
            {
                next = i + 1;
            }
            fields.close(open.line, last);
            stack.pop();
        }
        last = line;
        if rest == "---" || rest == "..." {
            fields.paths.push(String::new());
            continue;
        }
        while stack.len() < DEEPEST && (rest == "-" || rest.starts_with("- ")) {
            stack.push(Open { indent, step: Step::Item(std::mem::take(&mut next)), line });
            let after = rest[1..].trim_start_matches(' ');
            indent += rest.len() - after.len();
            rest = after;
        }
        let mut deepest = indent;
        if let Some((key, value)) = yaml_key(rest).filter(|_| stack.len() < DEEPEST) {
            stack.push(Open { indent, step: Step::Key(cap_path(key)), line });
            rest = value.trim_start();
        } else {
            deepest = indent.saturating_sub(1);
        }
        if rest.starts_with(['|', '>']) {
            block = Some(deepest);
        }
        fields.push_path(&mut budget, place(&stack));
    }
    for open in stack {
        fields.close(open.line, last);
    }
    fields
}

/// The names in a dotted key of TOML.
fn dotted(key: &str) -> Vec<Step> {
    let mut steps = vec![];
    let mut now = String::new();
    let mut quote = None;
    for c in key.chars() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if q == c => quote = None,
            (None, '.') => steps.push(Step::Key(std::mem::take(&mut now))),
            (None, c) if c.is_whitespace() => {}
            (_, c) => now.push(c),
        }
    }
    steps.push(Step::Key(now));
    steps
}

/// How a line of TOML changes the depth of brackets, and whether it ends inside a long text.
fn toml_rest(value: &str, inside: &mut Option<&'static str>, depth: &mut usize) {
    let mut rest = value;
    while !rest.is_empty() {
        if let Some(end) = *inside {
            let Some(at) = rest.find(end) else { return };
            *inside = None;
            rest = &rest[at + end.len()..];
            continue;
        }
        if let Some(quotes) = ["\"\"\"", "'''"].into_iter().find(|q| rest.starts_with(q)) {
            *inside = Some(quotes);
            rest = &rest[3..];
            continue;
        }
        let Some(c) = rest.chars().next() else { return };
        rest = &rest[c.len_utf8()..];
        match c {
            '#' => return,
            '[' | '{' => *depth += 1,
            ']' | '}' => *depth = depth.saturating_sub(1),
            '"' | '\'' => {
                let mut skip = false;
                let end = rest.char_indices().find(|(_, s)| {
                    let ends = *s == c && !skip;
                    skip = c == '"' && *s == '\\' && !skip;
                    ends
                });
                rest = end.map_or("", |(at, _)| &rest[at + 1..]);
            }
            _ => {}
        }
    }
}

fn toml(text: &str) -> Fields {
    let mut fields = Fields::default();
    let mut budget = 0usize;
    let mut table: Vec<Step> = vec![];
    let mut counts: HashMap<String, usize> = HashMap::new();
    let (mut head, mut open, mut last): (Option<usize>, Option<(usize, String)>, usize) = (None, None, 0);
    let (mut inside, mut depth) = (None, 0);
    for (line, full) in text.split('\n').enumerate() {
        let trimmed = full.trim();
        // Goes on with a value of an earlier line.
        if let Some((from, path)) = open.clone() {
            toml_rest(trimmed, &mut inside, &mut depth);
            fields.push_path(&mut budget, path);
            last = line;
            if inside.is_none() && depth == 0 {
                fields.close(from, line.saturating_sub(1));
                open = None;
            }
            continue;
        }
        if let Some(name) = trimmed.strip_prefix('[') {
            if let Some(head) = head.replace(line) {
                fields.close(head, last);
            }
            let many = name.starts_with('[');
            let name = name.trim_start_matches('[').split(']').next().unwrap_or_default();
            table = dotted(name);
            if many {
                let count = counts.entry(name.into()).or_default();
                table.push(Step::Item(*count));
                *count += 1;
            }
            fields.push_path(&mut budget, show(&table));
            last = line;
            continue;
        }
        let Some((key, value)) = trimmed.split_once('=').filter(|_| !trimmed.starts_with('#')) else {
            fields.push_path(&mut budget, show(&table));
            continue;
        };
        last = line;
        let path = show(table.iter().chain(&dotted(key)));
        toml_rest(value, &mut inside, &mut depth);
        if inside.is_some() || depth > 0 {
            open = Some((line, path.clone()));
        }
        fields.push_path(&mut budget, path);
    }
    if let Some(head) = head {
        fields.close(head, last);
    }
    fields
}

fn xml(text: &str) -> Option<Fields> {
    let options = roxmltree::ParsingOptions { allow_dtd: false, nodes_limit: 200_000, ..Default::default() };
    let document = roxmltree::Document::parse_with_options(text, options).ok()?;
    let starts: Vec<usize> = std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect();
    let line_of = |at: usize| starts.partition_point(|start| *start <= at) - 1;
    let mut fields = Fields { paths: vec![String::new(); starts.len()], ..Default::default() };
    let mut budget = 0usize;
    let mut begun = vec![false; starts.len()];
    let root = document.root_element();
    let root_path = cap_path(format!("/{}", root.tag_name().name()));
    let mut open = vec![(root, root_path, 0)];
    while let Some((node, path, depth)) = open.pop() {
        let range = node.range();
        let (first, end) = (line_of(range.start), line_of(range.end.saturating_sub(1)));
        // Those inside come later and are more precise. The first that begins in a line names it.
        let from = first + usize::from(std::mem::replace(&mut begun[first], true));
        if from <= end {
            for slot in &mut fields.paths[from..=end] {
                let next_budget = budget.saturating_sub(slot.len()) + path.len();
                if next_budget <= MAX_PATH_BYTES {
                    budget = next_budget;
                    slot.clone_from(&path);
                }
            }
        }
        fields.close(first, end.saturating_sub(1));
        if depth < DEEPEST {
            let children: Vec<_> = node.children().filter(roxmltree::Node::is_element).collect();
            let mut totals: HashMap<&str, usize> = HashMap::new();
            for child in &children {
                *totals.entry(child.tag_name().name()).or_default() += 1;
            }
            let mut seen: HashMap<&str, usize> = HashMap::new();
            let mut next_children = Vec::with_capacity(children.len());
            for child in children {
                let name = child.tag_name().name();
                let count = totals.get(name).copied().unwrap_or(0);
                let index = seen.entry(name).or_default();
                *index += 1;
                let child_path = if count > 1 {
                    cap_path(format!("{path}/{name}[{index}]"))
                } else {
                    cap_path(format!("{path}/{name}"))
                };
                next_children.push((child, child_path, depth + 1));
            }
            open.extend(next_children.into_iter().rev());
        }
    }
    Some(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(name: &str, text: &str) -> Vec<String> {
        Fields::of(name, text).unwrap().paths
    }

    #[test]
    fn json_knows_its_fields() {
        let text = "{\n  \"a\": 1,\n  \"b\": {\n    \"odd key\": [\n      1,\n      {\n        \"c\": \"}\"\n      }\n    ]\n  }\n}";
        let fields = Fields::of("x.json", text).unwrap();
        let want = ["", "a", "b", "b.\"odd key\"", "b.\"odd key\"[0]", "b.\"odd key\"[1]", "b.\"odd key\"[1].c"];
        assert_eq!(fields.paths[..7], want);
        assert_eq!(fields.ends, HashMap::from([(0, 9), (2, 8), (3, 7), (5, 6)]));
    }

    #[test]
    fn yaml_knows_its_fields() {
        let text = "on: push\njobs:\n  build:\n    steps:\n    - uses: a\n      with:\n        x: 1\n    - run: |\n        echo: no\n        more\n\n  test:\n    needs: [build]\n";
        let fields = Fields::of(".github/ci.yml", text).unwrap();
        let want = [
            "on",
            "jobs",
            "jobs.build",
            "jobs.build.steps",
            "jobs.build.steps[0].uses",
            "jobs.build.steps[0].with",
            "jobs.build.steps[0].with.x",
            "jobs.build.steps[1].run",
            "jobs.build.steps[1].run",
        ];
        assert_eq!(fields.paths[..9], want);
        assert_eq!(fields.paths[11..13], ["jobs.test", "jobs.test.needs"]);
        assert_eq!((fields.ends[&1], fields.ends[&2], fields.ends[&3]), (12, 9, 9));
        assert_eq!((fields.ends[&4], fields.ends[&7], fields.ends[&11]), (6, 9, 12));
        assert_eq!(paths("a.yaml", "- - a\n  - b\n- c"), ["[0][0]", "[0][1]", "[1]"]);
    }

    #[test]
    fn toml_knows_its_fields() {
        let text = "a = 1\n[b.\"c.d\"]\ne = [\n  1,\n]\n\n[[bin]]\nname = \"x\"\n[[bin]]\nname = \"\"\"\n[no]\n\"\"\"";
        let fields = Fields::of("Cargo.toml", text).unwrap();
        let e = "b.\"c.d\".e";
        let want = ["a", "b.\"c.d\"", e, e, e, "b.\"c.d\"", "bin[0]", "bin[0].name", "bin[1]"];
        assert_eq!(fields.paths[..9], want);
        assert_eq!(fields.paths[9..], ["bin[1].name", "bin[1].name", "bin[1].name"]);
        assert_eq!(fields.ends, HashMap::from([(1, 4), (2, 3), (6, 7), (8, 11), (9, 10)]));
    }

    #[test]
    fn xml_knows_its_fields() {
        let text = "<a>\n  <b>1</b>\n  <b>\n    <c/>\n  </b>\n</a>";
        let fields = Fields::of("a.xml", text).unwrap();
        assert_eq!(fields.paths, ["/a", "/a/b[1]", "/a/b[2]", "/a/b[2]/c", "/a/b[2]", "/a"]);
        assert_eq!(fields.ends, HashMap::from([(0, 4), (2, 3)]));
        assert!(Fields::of("a.xml", "<a>").is_none());
    }

    #[test]
    fn broken_files_harm_nothing() {
        let texts = [
            ("a.json", "{\"a\": [1, {\"b\": \"c\\\"\"}, // x\n 'q': ]}}} \"open\nü: 1"),
            ("a.yml", "a:\n - b: 'ü\n  - |\n   x\n\t- c\n\"q: 1\n-\n- - -"),
            ("a.toml", "[a\nb = [ \"\\\"\n'''\n]]]\n= 1\n[[ü]]\n\"\"\""),
            ("a.xml", "<ü><b c='1'>é</b>\n</ü>"),
        ];
        for (name, text) in texts {
            for end in (0..=text.len()).filter(|end| text.is_char_boundary(*end)) {
                if let Some(fields) = Fields::of(name, &text[..end]) {
                    let lines = text[..end].split('\n').count();
                    assert_eq!(fields.paths.len(), lines);
                    assert!(fields.ends.iter().all(|(from, to)| from < to && *to < lines), "{name} {end}");
                }
            }
        }
        let deep = "[".repeat(100_000);
        assert!(Fields::of("a.json", &deep).is_some());
    }
}
