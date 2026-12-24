//! GitHub wiki page helpers and `[[...]]` link rewriting.

/// The formats GitHub shows as a wiki page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Markdown,
    Other,
}

const MARKDOWN_EXTS: &[&str] = &["md", "markdown", "mdown", "mkdn", "mkd"];
const OTHER_EXTS: &[&str] =
    &["rst", "textile", "org", "asciidoc", "adoc", "asc", "creole", "mediawiki", "wiki", "pod", "rdoc"];
const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "gif", "svg", "webp"];

/// Returns the wiki page format for `path`, or `None` if it is not a page.
pub fn format(path: &str) -> Option<Format> {
    let ext = extension(path)?;
    if MARKDOWN_EXTS.iter().any(|e| ext.eq_ignore_ascii_case(e)) {
        Some(Format::Markdown)
    } else if OTHER_EXTS.iter().any(|e| ext.eq_ignore_ascii_case(e)) {
        Some(Format::Other)
    } else {
        None
    }
}

/// File name without folder and extension: `"guides/Deploying-it.md"` -> `"Deploying-it"`.
pub fn slug(path: &str) -> &str {
    let name = file_part(path);
    match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => name,
    }
}

/// Page title derived from `path`: the slug with `'-'` replaced by spaces.
pub fn title(path: &str) -> String {
    slug(path).replace('-', " ")
}

/// Returns `true` for GitHub's special layout pages (`_Sidebar`, `_Footer`, `_Header`).
pub fn is_special(path: &str) -> bool {
    let s = slug(path);
    s.eq_ignore_ascii_case("_sidebar") || s.eq_ignore_ascii_case("_footer") || s.eq_ignore_ascii_case("_header")
}

/// Builds a Markdown file name for a new wiki page from its title.
pub fn file_name(title: &str) -> Option<String> {
    let cleaned: String = title.chars().filter(|c| !c.is_control()).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    let stem: String = trimmed
        .chars()
        .map(|c| match c {
            ' ' | '/' | '\\' => '-',
            _ => c,
        })
        .collect();
    if stem.starts_with('.') || (stem.starts_with('_') && !is_special(&stem)) {
        return None;
    }
    let mut name = String::with_capacity(stem.len() + 3);
    name.push_str(&stem);
    name.push_str(".md");
    if name.len() > 200 {
        return None;
    }
    Some(name)
}

/// Finds the page path in `pages` that `name` refers to.
pub fn find<'a>(pages: &'a [String], name: &str) -> Option<&'a str> {
    let without_anchor = name.split('#').next().unwrap_or(name);
    let decoded = percent_decode(without_anchor.trim());
    let query = decoded.trim_start_matches('/');
    if query.is_empty() {
        return None;
    }

    let query_no_ext = if format(query).is_some() { strip_ext(query) } else { query };
    let has_dir = query_no_ext.contains('/');
    let folded_query = fold_name(query);
    let folded_query_no_ext = fold_name(query_no_ext);

    let mut best: Option<(u8, bool, usize, &'a str)> = None;

    for page in pages {
        let p = page.as_str();
        let p_norm = p.trim_start_matches('/');
        let p_no_ext = strip_ext(p_norm);
        let p_slug = slug(p_norm);

        let rank = if p_norm == query {
            Some(0)
        } else if p_no_ext == query_no_ext {
            Some(1)
        } else if !has_dir && p_slug == query_no_ext {
            Some(2)
        } else if fold_name(p_norm) == folded_query {
            Some(3)
        } else if fold_name(p_no_ext) == folded_query_no_ext || (!has_dir && fold_name(p_slug) == folded_query_no_ext) {
            Some(4)
        } else {
            None
        };

        if let Some(r) = rank {
            let key = (r, p_norm.contains('/'), p.len());
            if best.is_none_or(|b| key < (b.0, b.1, b.2)) {
                best = Some((key.0, key.1, key.2, p));
            }
        }
    }

    best.map(|b| b.3)
}

/// Finds the nearest special page (e.g. `_Sidebar` or `_Footer`) for `page`.
pub fn near<'a>(paths: &'a [String], page: &str, special: &str) -> Option<&'a str> {
    let want = slug(special);
    let mut dir = dir_part(page.trim_start_matches('/'));

    loop {
        if let Some(found) = paths.iter().find(|p| {
            let norm = p.trim_start_matches('/');
            dir_part(norm) == dir && slug(norm).eq_ignore_ascii_case(want) && format(norm).is_some()
        }) {
            return Some(found.as_str());
        }
        if dir.is_empty() {
            return None;
        }
        dir = dir_part(dir);
    }
}

/// Rewrites `[[...]]` wiki links in `text` into standard Markdown or HTML.
pub fn replace(text: &str, base: &str, pages: &[String], files: &[String]) -> String {
    let base = base.trim_end_matches('/');
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;
    let mut at_line_start = true;
    let mut fence: Option<(u8, usize)> = None;

    while i < len {
        if at_line_start {
            let line_end = find_line_end(bytes, i);
            let line = &text[i..line_end];

            if let Some((fch, flen)) = fence {
                out.push_str(line);
                if line_end < len {
                    out.push('\n');
                    i = line_end + 1;
                } else {
                    i = line_end;
                }
                if is_closing_fence(line, fch, flen) {
                    fence = None;
                }
                continue;
            } else if let Some(opened) = parse_opening_fence(line) {
                fence = Some(opened);
                out.push_str(line);
                if line_end < len {
                    out.push('\n');
                    i = line_end + 1;
                } else {
                    i = line_end;
                }
                continue;
            }
        }

        match bytes[i] {
            b'\n' => {
                out.push('\n');
                i += 1;
                at_line_start = true;
            }
            b'\\' => {
                at_line_start = false;
                out.push('\\');
                i += 1;
                if i < len {
                    let ch = text[i..].chars().next().unwrap();
                    out.push(ch);
                    i += ch.len_utf8();
                    if ch == '\n' {
                        at_line_start = true;
                    }
                }
            }
            b'`' => {
                at_line_start = false;
                let ticks = count_byte(bytes, i, b'`');
                if let Some(close) = find_closing_ticks(bytes, i + ticks, ticks) {
                    out.push_str(&text[i..close + ticks]);
                    i = close + ticks;
                } else {
                    out.push_str(&text[i..i + ticks]);
                    i += ticks;
                }
            }
            b'[' if i + 1 < len && bytes[i + 1] == b'[' => {
                at_line_start = false;
                let line_end = find_line_end(bytes, i);
                let rest = &text[i + 2..line_end];
                if rest.starts_with('[') {
                    out.push('[');
                    i += 1;
                } else if let Some(close) = find_wiki_close(rest) {
                    let inner = &rest[..close];
                    if inner.contains("[[") {
                        out.push('[');
                        i += 1;
                    } else if let Some(rewritten) = rewrite_wiki_link(inner, base, pages, files) {
                        out.push_str(&rewritten);
                        i = i + 2 + close + 2;
                    } else {
                        out.push_str(&text[i..i + 2 + close + 2]);
                        i = i + 2 + close + 2;
                    }
                } else {
                    out.push_str("[[");
                    i += 2;
                }
            }
            _ => {
                at_line_start = false;
                let start = i;
                i += 1;
                while i < len && !matches!(bytes[i], b'\n' | b'\\' | b'`' | b'[') {
                    i += 1;
                }
                out.push_str(&text[start..i]);
            }
        }
    }

    out
}

fn rewrite_wiki_link(inner: &str, base: &str, pages: &[String], files: &[String]) -> Option<String> {
    let trimmed = inner.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.eq_ignore_ascii_case("_toc_") {
        return Some(String::new());
    }

    let mut parts = inner.split('|');
    let first = parts.next()?.trim();
    if first.is_empty() {
        return None;
    }

    if is_image_ref(first) {
        return Some(render_image(first, parts, base, files));
    }

    let (label, target) = match inner.split_once('|') {
        Some((left, right)) => {
            let l = left.trim();
            let r = right.trim();
            if l.is_empty() || r.is_empty() {
                return None;
            }
            (l, r)
        }
        None => (trimmed, trimmed),
    };

    if is_external_url(target) {
        return Some(format!("[{}]({})", escape_md_brackets(label), encode_external_url(target)));
    }

    let (page_part, anchor) = match target.split_once('#') {
        Some((p, a)) => (p.trim(), Some(a)),
        None => (target, None),
    };
    if page_part.is_empty() {
        return None;
    }

    let resolved_slug = match find(pages, page_part) {
        Some(found) => slug(found).to_string(),
        None => percent_decode(page_part).trim_start_matches('/').replace(' ', "-"),
    };

    let mut url = format!("{base}/{}", encoded(&resolved_slug));
    if let Some(a) = anchor {
        url.push('#');
        url.push_str(&encoded(a));
    }

    Some(format!("[{}]({url})", escape_md_brackets(label)))
}

fn render_image<'a>(first: &str, opts: impl Iterator<Item = &'a str>, base: &str, files: &[String]) -> String {
    let src = if is_external_url(first) {
        encode_external_url(first)
    } else {
        let resolved = find_file(files, first).unwrap_or_else(|| first.trim_start_matches('/'));
        format!("{base}/{}", percent_encode_path(resolved))
    };

    let mut alt = String::new();
    let mut width: Option<String> = None;
    let mut height: Option<String> = None;

    for raw in opts {
        let part = raw.trim();
        if let Some((k, v)) = part.split_once('=') {
            let key = k.trim();
            let val = v.trim();
            if key.eq_ignore_ascii_case("alt") {
                alt = val.to_string();
            } else if key.eq_ignore_ascii_case("width") {
                width = Some(strip_px(val).to_string());
            } else if key.eq_ignore_ascii_case("height") {
                height = Some(strip_px(val).to_string());
            }
        }
    }

    if width.is_some() || height.is_some() {
        let mut html = format!("<img src=\"{}\" alt=\"{}\"", escape_html_attr(&src), escape_html_attr(&alt));
        if let Some(w) = width {
            html.push_str(&format!(" width=\"{}\"", escape_html_attr(&w)));
        }
        if let Some(h) = height {
            html.push_str(&format!(" height=\"{}\"", escape_html_attr(&h)));
        }
        html.push('>');
        html
    } else {
        format!("![{}]({src})", escape_md_brackets(&alt))
    }
}

fn find_file<'a>(files: &'a [String], target: &str) -> Option<&'a str> {
    let decoded = percent_decode(target.trim());
    let query = decoded.trim_start_matches('/');
    if query.is_empty() {
        return None;
    }
    let has_dir = query.contains('/');
    let query_lower = query.to_lowercase();

    let mut best: Option<(u8, bool, usize, &'a str)> = None;
    for f in files {
        let p = f.as_str();
        let norm = p.trim_start_matches('/');
        let name = file_part(norm);

        let rank = if norm == query {
            Some(0)
        } else if !has_dir && name == query {
            Some(1)
        } else if norm.to_lowercase() == query_lower {
            Some(2)
        } else if !has_dir && name.to_lowercase() == query_lower {
            Some(3)
        } else {
            None
        };

        if let Some(r) = rank {
            let key = (r, norm.contains('/'), p.len());
            if best.is_none_or(|b| key < (b.0, b.1, b.2)) {
                best = Some((key.0, key.1, key.2, p));
            }
        }
    }

    best.map(|b| b.3)
}

fn is_image_ref(s: &str) -> bool {
    let clean = s.split(&['#', '?'][..]).next().unwrap_or(s);
    extension(clean).is_some_and(|ext| IMAGE_EXTS.iter().any(|e| ext.eq_ignore_ascii_case(e)))
}

fn is_external_url(s: &str) -> bool {
    s.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("http://"))
        || s.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("https://"))
        || s.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("mailto:"))
}

fn strip_px(s: &str) -> &str {
    if s.len() >= 2 && s.is_char_boundary(s.len() - 2) && s[s.len() - 2..].eq_ignore_ascii_case("px") {
        s[..s.len() - 2].trim()
    } else {
        s
    }
}

fn file_part(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some((_, name)) => name,
        None => path,
    }
}

fn dir_part(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some((dir, _)) => dir,
        None => "",
    }
}

fn extension(path: &str) -> Option<&str> {
    let name = file_part(path);
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => Some(ext),
        _ => None,
    }
}

fn strip_ext(path: &str) -> &str {
    let dir = dir_part(path);
    let s = slug(path);
    if dir.is_empty() {
        s
    } else {
        // Safe: `path` starts with `dir` + '/' + `s`.
        &path[..dir.len() + 1 + s.len()]
    }
}

fn fold_name(s: &str) -> String {
    s.to_lowercase().replace(' ', "-")
}

pub(super) fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub(super) fn encoded(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            push_pct(&mut out, b);
        }
    }
    out
}

fn percent_encode_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for (idx, seg) in s.split('/').enumerate() {
        if idx > 0 {
            out.push('/');
        }
        out.push_str(&encoded(seg));
    }
    out
}

fn encode_external_url(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b > 0x20 && b < 0x7f && !matches!(b, b'(' | b')' | b'<' | b'>' | b'"' | b'[' | b']') {
            out.push(b as char);
        } else {
            push_pct(&mut out, b);
        }
    }
    out
}

fn push_pct(out: &mut String, b: u8) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push('%');
    out.push(HEX[(b >> 4) as usize] as char);
    out.push(HEX[(b & 0x0f) as usize] as char);
}

fn escape_md_brackets(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if matches!(ch, '[' | ']') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn escape_html_attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Finds the closing `]]` on the current line, matching balanced `[...]` inside first.
fn find_wiki_close(rest: &str) -> Option<usize> {
    let b = rest.as_bytes();
    let mut depth = 0usize;
    let mut j = 0;
    while j + 1 < b.len() {
        if b[j] == b'[' && b[j + 1] == b'[' {
            break;
        }
        if b[j] == b'[' {
            depth += 1;
            j += 1;
        } else if b[j] == b']' && b[j + 1] == b']' {
            if depth == 0 {
                return Some(j);
            }
            depth -= 1;
            j += 1;
        } else if b[j] == b']' {
            depth = depth.saturating_sub(1);
            j += 1;
        } else {
            j += 1;
        }
    }
    rest.find("]]")
}

fn find_line_end(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    while i < bytes.len() && bytes[i] != b'\n' {
        i += 1;
    }
    i
}

fn count_byte(bytes: &[u8], start: usize, target: u8) -> usize {
    let mut n = 0;
    while start + n < bytes.len() && bytes[start + n] == target {
        n += 1;
    }
    n
}

fn parse_opening_fence(line: &str) -> Option<(u8, usize)> {
    let b = line.strip_suffix('\r').unwrap_or(line).as_bytes();
    let indent = count_byte(b, 0, b' ');
    if indent > 3 || indent >= b.len() {
        return None;
    }
    let ch = b[indent];
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let run = count_byte(b, indent, ch);
    if run < 3 {
        return None;
    }
    if ch == b'`' && b[indent + run..].contains(&b'`') {
        return None;
    }
    Some((ch, run))
}

fn is_closing_fence(line: &str, fch: u8, flen: usize) -> bool {
    let b = line.strip_suffix('\r').unwrap_or(line).as_bytes();
    let indent = count_byte(b, 0, b' ');
    if indent > 3 || indent >= b.len() || b[indent] != fch {
        return false;
    }
    let run = count_byte(b, indent, fch);
    if run < flen {
        return false;
    }
    b[indent + run..].iter().all(|&c| c == b' ' || c == b'\t')
}

fn find_closing_ticks(bytes: &[u8], start: usize, count: usize) -> Option<usize> {
    let mut i = start;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            let next = if i + 1 < bytes.len() && bytes[i + 1] == b'\r' { i + 2 } else { i + 1 };
            if next < bytes.len() && bytes[next] == b'\n' {
                return None;
            }
            i += 1;
        } else if bytes[i] == b'`' {
            let run = count_byte(bytes, i, b'`');
            if run == count {
                return Some(i);
            }
            i += run;
        } else {
            i += 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "https://github.com/acme/oxel/wiki";

    fn list(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn format_markdown_and_other() {
        for ext in ["md", "MD", "markdown", "mdown", "mkdn", "mkd"] {
            assert_eq!(format(&format!("Home.{ext}")), Some(Format::Markdown));
        }
        for ext in ["rst", "TEXTILE", "org", "asciidoc", "adoc", "asc", "creole", "mediawiki", "wiki", "pod", "rdoc"] {
            assert_eq!(format(&format!("guides/Page.{ext}")), Some(Format::Other));
        }
        assert_eq!(format("images/logo.png"), None);
        assert_eq!(format("README"), None);
        assert_eq!(format(".md"), None);
    }

    #[test]
    fn slug_and_title_basics() {
        assert_eq!(slug("guides/Deploying-it.md"), "Deploying-it");
        assert_eq!(slug("Home.md"), "Home");
        assert_eq!(slug("v1.0.md"), "v1.0");
        assert_eq!(slug("NoExt"), "NoExt");
        assert_eq!(slug(".hidden"), ".hidden");
        assert_eq!(title("guides/Deploying-it.md"), "Deploying it");
        assert_eq!(title("Café-guide.md"), "Café guide");
    }

    #[test]
    fn special_pages_any_case() {
        assert!(is_special("_Sidebar.md"));
        assert!(is_special("guides/_footer.org"));
        assert!(is_special("_HEADER"));
        assert!(!is_special("_Notes.md"));
        assert!(!is_special("Sidebar.md"));
    }

    #[test]
    fn file_name_rules() {
        assert_eq!(file_name("Release: notes/2"), Some("Release:-notes-2.md".into()));
        assert_eq!(file_name("  a\\b\x07\nc  "), Some("a-bc.md".into()));
        assert_eq!(file_name("  a\\b \x07c  "), Some("a-b-c.md".into()));
        assert_eq!(file_name("日本語 ページ"), Some("日本語-ページ.md".into()));
        assert_eq!(file_name("_Sidebar"), Some("_Sidebar.md".into()));
        assert_eq!(file_name("_footer"), Some("_footer.md".into()));
        assert_eq!(file_name("_Private"), None);
        assert_eq!(file_name(".hidden"), None);
        assert_eq!(file_name("   \t\n "), None);
        assert_eq!(file_name(&"a".repeat(197)), Some(format!("{}.md", "a".repeat(197))));
        assert_eq!(file_name(&"a".repeat(198)), None);
    }

    #[test]
    fn find_exact_and_loose_priority() {
        let pages =
            list(&["Home.md", "guides/Deploying-it.md", "other/Deploying-it.md", "Deploying-It.md", "Café-notes.md"]);
        assert_eq!(find(&pages, "guides/Deploying-it"), Some("guides/Deploying-it.md"));
        assert_eq!(find(&pages, "guides/Deploying-it.md#install"), Some("guides/Deploying-it.md"));
        assert_eq!(find(&pages, "Deploying-it"), Some("other/Deploying-it.md"));
        assert_eq!(find(&pages, "deploying it"), Some("Deploying-It.md"));
        assert_eq!(find(&pages, "Caf%C3%A9%20notes#top"), Some("Café-notes.md"));
        assert_eq!(find(&pages, "Missing"), None);
    }

    #[test]
    fn find_prefers_root_then_shortest() {
        let pages = list(&["a/b/Intro.md", "x/Intro.md"]);
        assert_eq!(find(&pages, "Intro"), Some("x/Intro.md"));

        let pages_with_root = list(&["a/Intro.md", "Intro.md"]);
        assert_eq!(find(&pages_with_root, "intro"), Some("Intro.md"));
    }

    #[test]
    fn near_walks_up_folders() {
        let paths = list(&["_Sidebar.md", "guides/_Sidebar.md", "guides/sub/_Footer.org"]);
        assert_eq!(near(&paths, "guides/sub/Page.md", "_Sidebar"), Some("guides/_Sidebar.md"));
        assert_eq!(near(&paths, "guides/sub/Page.md", "_Footer"), Some("guides/sub/_Footer.org"));
        assert_eq!(near(&paths, "other/Page.md", "_Sidebar"), Some("_Sidebar.md"));
        assert_eq!(near(&paths, "Home.md", "_Footer"), None);
    }

    #[test]
    fn replace_page_links_and_anchors() {
        let pages = list(&["guides/Deploying-it.md", "Café.md"]);
        let out = replace("See [[Deploying it]] and [[Read more|Deploying it#sec 1]].", BASE, &pages, &[]);
        assert_eq!(
            out,
            format!("See [Deploying it]({BASE}/Deploying-it) and [Read more]({BASE}/Deploying-it#sec%201).")
        );

        let missing = replace("Go to [[New Page#top]] and [[Café]].", BASE, &pages, &[]);
        assert_eq!(missing, format!("Go to [New Page#top]({BASE}/New-Page#top) and [Café]({BASE}/Caf%C3%A9)."));
    }

    #[test]
    fn replace_external_links() {
        let out = replace("Visit [[Oxel|https://example.com/a b(1)]].", BASE, &[], &[]);
        assert_eq!(out, "Visit [Oxel](https://example.com/a%20b%281%29).");
    }

    #[test]
    fn replace_images_and_html_attrs() {
        let files = list(&["images/a.png", "pics/photo.webp"]);
        assert_eq!(replace("[[photo.webp]]", BASE, &[], &files), format!("![]({BASE}/pics/photo.webp)"));
        assert_eq!(
            replace("[[/images/a.png|alt=A [1]]]", BASE, &[], &files),
            format!("![A \\[1\\]]({BASE}/images/a.png)")
        );
        assert_eq!(
            replace("[[/images/a.png|alt=Words \"&\" <x>|width=300px|height=120]]", BASE, &[], &files),
            format!(
                "<img src=\"{BASE}/images/a.png\" alt=\"Words &quot;&amp;&quot; &lt;x&gt;\" width=\"300\" height=\"120\">"
            )
        );
    }

    #[test]
    fn replace_removes_toc() {
        assert_eq!(replace("[[_TOC_]]\n# Heading", BASE, &[], &[]), "\n# Heading");
    }

    #[test]
    fn replace_skips_code_and_escapes() {
        let pages = list(&["Home.md"]);
        let src = concat!(
            "```rust\n[[Home]]\n```\n",
            "   ~~~~\n[[Home]]\n   ~~~~\n",
            "Inline `[[Home]]` and ``a ` [[Home]]``.\n",
            "Escaped \\[[Home]] and unescaped \\\\[[Home]].\n",
            "Unclosed `tick then [[Home]].\n",
        );
        let out = replace(src, BASE, &pages, &[]);
        let expected = concat!(
            "```rust\n[[Home]]\n```\n",
            "   ~~~~\n[[Home]]\n   ~~~~\n",
            "Inline `[[Home]]` and ``a ` [[Home]]``.\n",
            "Escaped \\[[Home]] and unescaped \\\\[Home](https://github.com/acme/oxel/wiki/Home).\n",
            "Unclosed `tick then [Home](https://github.com/acme/oxel/wiki/Home).\n",
        );
        assert_eq!(out, expected);
    }

    #[test]
    fn replace_handles_nested_unclosed_and_non_ascii() {
        let pages = list(&["Home.md", "日本語.md"]);
        assert_eq!(replace("[[unclosed\nHome]]", BASE, &pages, &[]), "[[unclosed\nHome]]");
        assert_eq!(replace("[[[Home]]]", BASE, &pages, &[]), format!("[[Home]({BASE}/Home)]"));
        assert_eq!(replace("[[bad [[Home]]", BASE, &pages, &[]), format!("[[bad [Home]({BASE}/Home)"));
        assert_eq!(replace("[[]] [[   ]] [[|Home]] [[A|]]", BASE, &pages, &[]), "[[]] [[   ]] [[|Home]] [[A|]]");
        assert_eq!(
            replace("é \\é [[日本語]] [rel](a.md) ![img](b.png)", BASE, &pages, &[]),
            format!("é \\é [日本語]({BASE}/%E6%97%A5%E6%9C%AC%E8%AA%9E) [rel](a.md) ![img](b.png)")
        );
    }

    #[test]
    fn replace_fence_length_and_indent_rules() {
        let pages = list(&["Home.md"]);
        // 4-backtick fence is not closed by 3 backticks.
        let src = "````\n```\n[[Home]]\n````\n[[Home]]";
        assert_eq!(replace(src, BASE, &pages, &[]), format!("````\n```\n[[Home]]\n````\n[Home]({BASE}/Home)"));
        // 4 leading spaces is not a fenced code block.
        let indented = "    ~~~\n[[Home]]\n    ~~~";
        assert_eq!(replace(indented, BASE, &pages, &[]), format!("    ~~~\n[Home]({BASE}/Home)\n    ~~~"));
    }

    #[test]
    fn replace_escapes_brackets_in_label() {
        let pages = list(&["Notes.md"]);
        assert_eq!(replace("[[A [1] B|Notes]]", BASE, &pages, &[]), format!("[A \\[1\\] B]({BASE}/Notes)"));
    }
}
