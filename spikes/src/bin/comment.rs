//! Q2: do real GitHub comments look right when drawn natively?
//! Usage: comment <file.html>...
use gpui_kit::base::TextSelection;
use gpui_kit::*;
use spikes::html::Style;
use spikes::{html::*, ms, richtext::RichText, usage};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

struct Doc { name: String, blocks: Vec<Block> }
struct Page { docs: Vec<Doc>, rows: Vec<(usize, Option<usize>)>, cache: Entity<Lru>, list: ListState, images: HashMap<String, Arc<std::path::Path>>, open: HashSet<ElementId>, started: Instant, first: bool }
/// GPUI keeps every decoded image until told otherwise. This drops the ones unused for a second once they pass LIMIT.
struct Lru { items: HashMap<u64, (ImageCacheItem, Instant)>, peak: usize }
static LIMIT: std::sync::LazyLock<usize> = std::sync::LazyLock::new(|| std::env::var("LIMIT").map_or(64, |l| l.parse::<usize>().unwrap()) << 20);
fn bytes(i: &ImageCacheItem) -> usize { match i.get() { Some(Ok(r)) => (0..r.frame_count()).map(|f| { let s = r.size(f); s.width.0 as usize * s.height.0 as usize * 4 }).sum(), _ => 0 } }
impl ImageCache for Lru {
    fn load(&mut self, resource: &Resource, window: &mut Window, cx: &mut App) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new(); resource.hash(&mut h);
        let (key, now) = (h.finish(), Instant::now());
        if !self.items.contains_key(&key) {
            let mut total: usize = self.items.values().map(|(i, _)| bytes(i)).sum();
            self.peak = self.peak.max(total);
            let mut old: Vec<_> = self.items.iter().filter(|(_, (_, t))| now.duration_since(*t).as_secs_f32() > 1.).map(|(k, (_, t))| (*t, *k)).collect();
            old.sort();
            for (_, k) in old {
                if total <= *LIMIT { break }
                let (item, _) = self.items.remove(&k).unwrap();
                total -= bytes(&item);
                if let Some(Ok(image)) = item.get() { cx.drop_image(image, Some(window)) }
            }
            self.items.insert(key, (ImageCacheItem::new(resource, cx), now));
        }
        let slot = self.items.get_mut(&key).unwrap();
        slot.1 = now;
        slot.0.use_image(window)
    }
}

/// Walks one comment while drawing it, handing out ids and reading order.
struct Draw<'a> { doc: usize, next: u64, window: &'a Window, images: &'a HashMap<String, Arc<std::path::Path>>, open: &'a HashSet<ElementId>, view: Entity<Page> }

thread_local! { static SEEN: std::cell::RefCell<Vec<f64>> = const { std::cell::RefCell::new(vec![]) }; }
thread_local! { static SLOW: std::cell::RefCell<Vec<(f64, usize)>> = const { std::cell::RefCell::new(vec![]) }; }
const MONO: &str = "Menlo";
fn muted() -> Rgba { rgb(0x59636e) }
fn border() -> Rgba { rgb(0xd1d9e0) }

impl Draw<'_> {
    fn id(&mut self) -> ElementId { self.next += 1; ElementId::NamedInteger("t".into(), (self.doc as u64) << 32 | self.next) }

    fn text(&mut self, parts: &[(&str, &Style)], mono: bool) -> RichText {
        let (mut text, mut marks, mut fonts, mut code, mut links) = (String::new(), vec![], vec![], vec![], vec![]);
        for (t, s) in parts {
            let r = text.len()..text.len() + t.len();
            text.push_str(t);
            let color = s.link.as_ref().map(|_| rgb(0x0969da).into()).or(s.color.map(|c| rgb(c).into())).or((s.small).then(|| muted().into()));
            marks.push((r.clone(), HighlightStyle {
                color, font_weight: s.bold.then_some(FontWeight::SEMIBOLD), font_style: s.italic.then_some(FontStyle::Italic),
                background_color: s.bg.map(|c| rgb(c).into()), strikethrough: s.strike.then(|| StrikethroughStyle { thickness: px(1.), color: None }), ..Default::default()
            }));
            if s.code && !mono { fonts.push((r.clone(), MONO.into())); code.push(r.clone()) }
            if let Some(l) = &s.link { links.push((r, l.clone())) }
        }
        let text = SharedString::from(text);
        let id = self.id();
        let styled = StyledText::new(text.clone()).with_highlights(marks).with_font_family_overrides(fonts);
        RichText { id, order: (self.doc as u64) << 32 | self.next, text, styled, code, links }
    }

    /// A paragraph. Text-only runs become one wrapped element; images make it a wrapping row.
    fn inline(&mut self, text: &[Inline], center: bool) -> AnyElement {
        let has_image = text.iter().any(|i| matches!(i, Inline::Image { .. }));
        let mut lines: Vec<Vec<&Inline>> = vec![vec![]];
        for i in text { if matches!(i, Inline::Break) { lines.push(vec![]) } else { lines.last_mut().unwrap().push(i) } }
        let col = div().flex().flex_col().w_full().min_w_0();
        col.children(lines.into_iter().map(|line| {
            if !has_image {
                let parts: Vec<_> = line.iter().filter_map(|i| if let Inline::Text(t, s) = i { Some((t.as_str(), s)) } else { None }).collect();
                if parts.is_empty() { return div().h(px(21.)).into_any_element() }
                // GPUI ignores text alignment when it maps positions, so center the element, not the text.
                let t = div().min_w_0().max_w_full().child(self.text(&parts, false));
                return if center { div().w_full().flex().justify_center().child(t) } else { t.w_full() }.into_any_element();
            }
            let row = div().flex().flex_row().flex_wrap().items_center().gap_x(px(4.)).gap_y(px(4.)).w_full();
            let row = if center { row.justify_center() } else { row };
            row.children(line.into_iter().flat_map(|i| match i {
                Inline::Image { src, alt, w, h, .. } => vec![match self.images.get(src) {
                    Some(p) => { let m = img(p.clone()).max_w_full(); let m = if let Some(w) = w { m.w(px(*w)) } else { m }; if let Some(h) = h { m.h(px(*h)) } else { m }.into_any_element() }
                    None => div().px_1().border_1().border_color(border()).text_color(muted()).child(if alt.is_empty() { "image".to_string() } else { alt.clone() }).into_any_element(),
                }],
                Inline::Text(t, s) => t.split_inclusive(' ').filter(|w| !w.trim().is_empty()).map(|w| self.text(&[(w, s)], false).into_any_element()).collect(),
                Inline::Break => vec![],
            }).collect::<Vec<_>>()).into_any_element()
        }).collect::<Vec<_>>()).into_any_element()
    }

    /// Natural column widths from measured text. Too wide: narrow columns keep theirs, wide ones share the rest.
    fn columns(&self, rows: &[Vec<Cell>], cols: usize) -> Vec<f32> {
        let measure = |t: &str, s: &Style, head: bool| {
            let mut f = font(if s.code { MONO } else { ".SystemUIFont" });
            if s.bold || head { f.weight = FontWeight::SEMIBOLD }
            let run = TextRun { len: t.len(), font: f, color: black(), background_color: None, underline: None, strikethrough: None };
            f32::from(self.window.text_system().shape_line(t.replace('\n', " ").into(), px(14.), &[run], None).width)
        };
        let cell = |c: &Cell| c.blocks.iter().map(|b| match b {
            Block::Para { text, .. } => text.split(|i| matches!(i, Inline::Break)).map(|l| l.iter().map(|i| match i { Inline::Text(t, s) => measure(t, s, c.head), Inline::Image { w, .. } => w.unwrap_or(90.) + 4., _ => 0. }).sum()).fold(0f32, f32::max),
            _ => 200.,
        }).fold(0f32, f32::max) + 29.;
        let mut w: Vec<f32> = (0..cols).map(|c| rows.iter().filter_map(|r| r.get(c)).map(cell).fold(44., f32::max)).collect();
        let (mut left, mut open) = (f32::from(self.window.viewport_size().width) - 84., (0..cols).collect::<Vec<_>>());
        if w.iter().sum::<f32>() <= left { return w }
        loop {
            let share = left / open.len().max(1) as f32;
            let (fit, wide): (Vec<_>, Vec<_>) = open.iter().partition(|&&c| w[c] <= share);
            if fit.is_empty() { for c in wide { w[c] = share } return w }
            for c in fit { left -= w[c] }
            open = wide;
        }
    }

    fn blocks(&mut self, blocks: &[Block], tight: bool) -> Vec<AnyElement> {
        let n = blocks.len();
        blocks.iter().enumerate().map(|(i, b)| {
            let gap = if i + 1 == n { 0. } else if tight { 4. } else { 16. };
            div().w_full().min_w_0().mb(px(gap)).child(self.block(b)).into_any_element()
        }).collect()
    }

    fn block(&mut self, b: &Block) -> AnyElement {
        match b {
            Block::Para { text, center } => self.inline(text, *center),
            Block::Heading(level, text, center) => {
                let size = [28., 21., 17.5, 14., 12.25, 11.9][*level as usize - 1];
                let d = div().w_full().mt(px(8.)).font_weight(FontWeight::SEMIBOLD).text_size(px(size)).line_height(px(size * 1.25)).child(self.inline(text, *center));
                if *level <= 2 { d.pb(px(6.)).border_b_1().border_color(border()) } else if *level == 6 { d.text_color(muted()) } else { d }.into_any_element()
            }
            Block::Code(text) => {
                let parts: Vec<_> = text.iter().filter_map(|i| if let Inline::Text(t, s) = i { Some((t.as_str(), s)) } else { None }).collect();
                let id = self.id();
                div().id(id).w_full().p(px(16.)).rounded(px(6.)).bg(rgb(0xf6f8fa)).overflow_x_scroll().font_family(MONO).text_size(px(11.9)).line_height(px(17.25)).whitespace_nowrap().child(self.text(&parts, true)).into_any_element()
            }
            Block::List { ordered, items } => div().flex().flex_col().gap(px(4.)).w_full().children(items.iter().enumerate().map(|(i, item)| {
                let mark = match (item.task, ordered) {
                    (Some(done), _) => {
                        let c = div().mt(px(4.)).size(px(13.)).rounded(px(3.)).border_1().flex().items_center().justify_center().text_size(px(10.)).line_height(px(12.));
                        if done { c.bg(rgb(0x0969da)).border_color(rgb(0x0969da)).text_color(rgb(0xffffff)).child("✓") } else { c.border_color(rgb(0x818b98)) }.into_any_element()
                    }
                    (None, Some(start)) => div().child(format!("{}.", start + i)).into_any_element(),
                    _ => div().child("•").into_any_element(),
                };
                div().flex().flex_row().w_full().child(div().w(px(28.)).flex_none().pr(px(8.)).flex().justify_end().child(mark)).child(div().flex_1().min_w_0().children(self.blocks(&item.blocks, true)))
            }).collect::<Vec<_>>()).into_any_element(),
            Block::Quote(b) => div().w_full().pl(px(14.)).border_l_4().border_color(border()).text_color(muted()).children(self.blocks(b, false)).into_any_element(),
            Block::Alert(kind, b) => {
                let (color, mark) = match kind.as_str() { "note" => (0x0969da, "ⓘ"), "tip" => (0x1a7f37, "✦"), "important" => (0x8250df, "❗"), "warning" => (0x9a6700, "⚠"), _ => (0xd1242f, "⛔") };
                let title = format!("{mark}  {}{}", kind[..1].to_uppercase(), &kind[1..]);
                div().w_full().px(px(14.)).py(px(8.)).border_l_4().border_color(rgb(color)).child(div().mb(px(12.)).font_weight(FontWeight::MEDIUM).text_color(rgb(color)).child(title)).children(self.blocks(b, false)).into_any_element()
            }
            Block::Table(rows) => {
                let id = self.id();
                let cols = rows.iter().map(Vec::len).max().unwrap_or(1);
                let widths = self.columns(rows, cols);
                div().id(id).w_full().overflow_x_scroll().child(div().flex().flex_col().border_t_1().border_l_1().border_color(border()).w(px(widths.iter().sum::<f32>())).max_w_full().children(rows.iter().enumerate().map(|(y, r)| {
                    let total: f32 = widths.iter().sum();
                    div().flex().flex_row().w_full().bg(if y % 2 == 0 && y > 0 { rgb(0xf6f8fa) } else { rgb(0xffffff) }).children(r.iter().enumerate().map(|(x, c)| {
                        let d = div().w(relative(widths[x] / total)).min_w_0().px(px(13.)).py(px(6.)).border_r_1().border_b_1().border_color(border()).children(self.blocks(&c.blocks, false));
                        if c.head { d.font_weight(FontWeight::SEMIBOLD).text_center() } else { d }
                    }).collect::<Vec<_>>())
                }).collect::<Vec<_>>())).into_any_element()
            }
            Block::Details { summary, open, blocks } => {
                let id = self.id();
                // `open` holds sections the reader has flipped from their default.
                let shown = (*open || std::env::var("OPEN_ALL").is_ok()) != self.open.contains(&id);
                let (view, key) = (self.view.clone(), id.clone());
                let head = div().id(id).flex().flex_row().gap(px(6.)).cursor_pointer().child(if shown { "▾" } else { "▸" }).child(div().flex_1().min_w_0().child(self.inline(summary, false)))
                    .on_click(move |_, _, cx| view.update(cx, |p, cx| { if !p.open.remove(&key) { p.open.insert(key.clone()); } p.list.remeasure(); cx.notify() }));
                let d = div().w_full().child(head);
                if shown { d.child(div().mt(px(8.)).w_full().children(self.blocks(blocks, false))) } else { d }.into_any_element()
            }
            Block::Rich(kind, src) => div().w_full().border_1().border_color(border()).rounded(px(6.)).p(px(12.)).child(div().text_color(muted()).mb(px(8.)).child(format!("{kind} (shown as source)"))).child(div().font_family(MONO).text_size(px(11.9)).child(src.clone())).into_any_element(),
            Block::Rule => div().w_full().h(px(3.)).my(px(8.)).bg(border()).into_any_element(),
        }
    }
}

impl Page {
    /// SCROLL=1: run through every document at 6,000 px/s, twice, and report frame times and memory.
    fn auto_scroll(&mut self, pass: u8, last: ListOffset, frames: std::rc::Rc<std::cell::RefCell<(gpui_kit::profiler::FrameTimingCollector, Vec<f64>)>>, window: &mut Window, cx: &mut Context<Self>) {
        for e in frames.borrow_mut().0.collect_unseen() { if let gpui_kit::profiler::FrameEvent::Draw(f) = e { let d = ms(f.draw_duration()); SEEN.with(|s| s.borrow_mut().push(d)); if d > 8.33 { SLOW.with(|s| s.borrow_mut().push((d, last.item_ix))) } } }
        self.list.scroll_by(px(std::env::var("SCROLL").unwrap().parse().unwrap()));
        let now = self.list.logical_scroll_top();
        if now.item_ix == last.item_ix && now.offset_in_item == last.offset_in_item && now.item_ix > 0 {
            let v = SEEN.with(|s| std::mem::take(&mut *s.borrow_mut()));
            println!("pass {pass}: {} frames, draw {}, over 8.3 ms: {}, memory {:.0} MB", v.len(), spikes::percentiles(v.clone()), v.iter().filter(|d| **d > 8.33).count(), usage().0);
            let mut slow = SLOW.with(|s| std::mem::take(&mut *s.borrow_mut()));
            slow.sort_by(|a, b| b.0.total_cmp(&a.0));
            println!("  slowest: {}", slow.iter().take(5).map(|(d, r)| { let (doc, b) = self.rows[*r]; format!("{d:.0} ms near {} block {b:?}", self.docs[doc].name) }).collect::<Vec<_>>().join("; "));
            println!("  images held: {:.0} MB", self.cache.read(cx).items.values().map(|(i, _)| bytes(i)).sum::<usize>() as f64 / 1048576.);
            if pass.to_string() == std::env::var("PASSES").unwrap_or("2".into()) { if std::env::var("HOLD").is_err() { cx.quit() } return }
            self.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.) });
            cx.on_next_frame(window, move |p, w, cx| p.auto_scroll(pass + 1, ListOffset { item_ix: 0, offset_in_item: px(-1.) }, frames, w, cx));
        } else { cx.on_next_frame(window, move |p, w, cx| p.auto_scroll(pass, now, frames, w, cx)); }
        cx.notify();
    }
    fn card(&self, i: usize, view: &Entity<Page>, window: &Window) -> Div {
        let d = &self.docs[i];
        let mut draw = Draw { doc: i, next: 0, window, images: &self.images, open: &self.open, view: view.clone() };
        div().w_full().border_1().border_color(border()).rounded(px(6.)).child(div().w_full().px(px(16.)).py(px(8.)).bg(rgb(0xf6f8fa)).rounded_t(px(6.)).border_b_1().border_color(border()).text_color(muted()).child(d.name.clone()))
            .child(div().w_full().p(px(16.)).children(draw.blocks(&d.blocks, false)))
    }
}

impl Page {
    /// One list row: a comment's header (None) or one of its top-level blocks, so a long comment is never laid out whole.
    fn row(&self, r: usize, view: &Entity<Page>, window: &Window) -> Div {
        let (doc, block) = self.rows[r];
        let d = &self.docs[doc];
        let pad = div().px(px(24.));
        let Some(b) = block else {
            return pad.pt(px(if r == 0 { 24. } else { 0. })).child(div().w_full().px(px(16.)).py(px(8.)).bg(rgb(0xf6f8fa)).rounded_t(px(6.)).border_1().border_color(border()).text_color(muted()).child(d.name.clone()));
        };
        let mut draw = Draw { doc, next: (b as u64 + 1) << 16, window, images: &self.images, open: &self.open, view: view.clone() };
        let last = b + 1 == d.blocks.len();
        let body = div().w_full().px(px(16.)).pt(px(if b == 0 { 16. } else { 0. })).pb(px(16.)).border_l_1().border_r_1().border_color(border()).flex().flex_col().child(draw.block(&d.blocks[b]));
        if last { pad.pb(px(16.)).child(body.border_b_1().rounded_b(px(6.))) } else { pad.child(body) }
    }
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.first) {
            let t = self.started;
            cx.on_next_frame(window, move |p, window, cx| {
                println!("first frame {:.0} ms after launch, memory {:.0} MB", ms(t.elapsed()), usage().0);
                if std::env::var("SCROLL").is_ok() {
                    gpui_kit::profiler::set_trace_enabled(true);
                    let frames = std::rc::Rc::new(std::cell::RefCell::new((gpui_kit::profiler::FrameTimingCollector::new(), vec![])));
                    p.auto_scroll(1, ListOffset { item_ix: 0, offset_in_item: px(-1.) }, frames, window, cx);
                }
            });
        }
        let view = cx.entity();
        // Default: only build what is on screen, as the real app will. EAGER=1 lays out every document.
        let body = if std::env::var("EAGER").is_ok() {
            let cards: Vec<_> = (0..self.docs.len()).map(|i| self.card(i, &view, window)).collect();
            div().id("scroll").size_full().overflow_y_scroll().p(px(24.)).child(div().flex().flex_col().gap(px(16.)).w_full().children(cards)).into_any_element()
        } else if std::env::var("BYDOC").is_err() {
            list(self.list.clone(), move |i, window, cx| view.read(cx).row(i, &view, window).into_any_element()).size_full().into_any_element()
        } else {
            list(self.list.clone(), move |i, window, cx| div().px(px(24.)).pt(px(if i == 0 { 24. } else { 0. })).pb(px(16.)).child(view.read(cx).card(i, &view, window)).into_any_element()).size_full().into_any_element()
        };
        div().id("page").on_mouse_up(MouseButton::Left, |_, window, cx| {
            let t = TextSelection::selected_text(window, cx);
            if !t.is_empty() { println!("selected {} characters: {:?} ... {:?}", t.chars().count(), t.chars().take(60).collect::<String>(), t.chars().rev().take(40).collect::<Vec<_>>().into_iter().rev().collect::<String>()) }
        }).size_full().bg(rgb(0xffffff)).text_color(rgb(0x1f2328)).text_size(px(14.)).line_height(px(21.)).child(if std::env::var("KEEP").is_ok() { body } else { image_cache(self.cache.clone()).size_full().child(body).into_any_element() })
    }
}

fn main() {
    let started = Instant::now();
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data");
    let images = std::fs::read_to_string(root.join(std::env::var("IMG").unwrap_or("img".into())).join("index.tsv")).unwrap_or_default().lines().filter(|_| std::env::var("NOIMG").is_err()).filter(|l| std::env::var("SKIP").is_ok_and(|x| l.ends_with(&x)) == false).filter_map(|l| l.split_once('\t')).map(|(u, p)| (u.to_string(), std::path::Path::new(p).into())).collect();
    let (mut parser, t) = (Parser::default(), Instant::now());
    let docs: Vec<_> = std::env::args().skip(1).map(|f| (std::path::Path::new(&f).file_stem().unwrap().to_string_lossy().to_string(), parser.parse(&std::fs::read_to_string(&f).unwrap()))).collect();
    println!("{} documents parsed in {:.1} ms, tags without a rule: {:?}", docs.len(), ms(t.elapsed()), parser.unknown);
    if std::env::var("PARSE_ONLY").is_ok() { return }
    let data = std::cell::RefCell::new(Some((docs, images)));
    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        let bounds = Bounds::centered(None, size(px(860.), px(1000.)), cx);
        let (docs, images) = data.borrow_mut().take().unwrap();
        let docs: Vec<Doc> = docs.into_iter().map(|(name, blocks)| Doc { name, blocks }).collect();
        gpui_kit::open_window(WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), inactive_frame_interval: None, ..Default::default() }, cx, move |_, cx| {
            let cache = cx.new(|_| Lru { items: HashMap::new(), peak: 0 });
            let rows: Vec<_> = if std::env::var("BYDOC").is_ok() { (0..docs.len()).map(|d| (d, None)).collect() } else { docs.iter().enumerate().flat_map(|(d, x)| std::iter::once((d, None)).chain((0..x.blocks.len()).map(move |b| (d, Some(b))))).collect() };
            cx.new(|_| Page { list: ListState::new(rows.len(), ListAlignment::Top, px(600.)), rows, cache, docs, images, open: HashSet::new(), started, first: true })
        }).detach_and_log_err(cx);
    });
}
