//! Q1: can GPUI scroll a highlighted 50,000-line diff without dropping frames?
//! Usage: diff <file.diff> [max_lines]   env: BENCH=1 measure and quit, WRAP=1 wrap long lines
use gpui_kit::component::Rope;
use gpui_kit::component::highlighter::{HighlightTheme, SyntaxHighlighter};
use gpui_kit::*;
use spikes::*;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
enum Kind { File, Hunk, Ctx, Add, Del }
const MAX_LINE: usize = 2_000;
type Span = (u32, u32, Hsla);
type FileSpans = Vec<(usize, Box<[Span]>)>;
struct Row { kind: Kind, old: u32, new: u32, file: usize, text: SharedString }
struct FileInfo { lang: &'static str, rows: Range<usize> }

fn lang_of(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "go" => "go", "rs" => "rust", "ts" | "tsx" => "typescript", "py" => "python", "sh" => "bash", _ => "text",
    }
}

fn parse(src: &str, max: usize) -> (Vec<Row>, Vec<FileInfo>) {
    let (mut rows, mut files): (Vec<Row>, Vec<FileInfo>) = (vec![], vec![]);
    let (mut o, mut n, mut in_hunk) = (0, 0, false);
    for line in src.lines() {
        if let Some(rest) = line.strip_prefix("diff --git a/") {
            if rows.len() >= max { break; }
            if let Some(f) = files.last_mut() { f.rows.end = rows.len(); }
            let path = rest.split(" b/").next().unwrap_or(rest).to_string();
            files.push(FileInfo { lang: lang_of(&path), rows: rows.len()..rows.len() });
            rows.push(Row { kind: Kind::File, old: 0, new: 0, file: files.len() - 1, text: path.into() });
            in_hunk = false;
        } else if line.starts_with("@@") {
            let num = |c: char| line.split(c).nth(1).and_then(|s| s.split([',', ' ']).next()).and_then(|s| s.parse().ok()).unwrap_or(1);
            (o, n, in_hunk) = (num('-'), num('+'), true);
            rows.push(Row { kind: Kind::Hunk, old: 0, new: 0, file: files.len() - 1, text: line.to_string().into() });
        } else if in_hunk && !line.starts_with('\\') {
            let (kind, text) = match line.as_bytes().first() {
                Some(b'+') => (Kind::Add, &line[1..]),
                Some(b'-') => (Kind::Del, &line[1..]),
                Some(_) => (Kind::Ctx, &line[1..]),
                None => (Kind::Ctx, ""),
            };
            // One minified line of 197,531 characters cost 30 ms to lay out. Cap what is drawn.
            let mut text = text.replace('\t', "    ");
            if text.len() > MAX_LINE { let cut = text.floor_char_boundary(MAX_LINE); text.truncate(cut); text.push('…'); }
            rows.push(Row { kind, old: o, new: n, file: files.len() - 1, text: text.into() });
            if kind != Kind::Add { o += 1 }
            if kind != Kind::Del { n += 1 }
        }
    }
    let len = rows.len();
    if let Some(f) = files.last_mut() { f.rows.end = len; }
    (rows, files)
}

/// Highlights one file: the new side for added and context lines, the old side for deleted ones.
fn highlight(rows: &[Row], f: &FileInfo, cache: &mut HashMap<&'static str, SyntaxHighlighter>, theme: &HighlightTheme) -> FileSpans {
    let mut out = vec![];
    if f.lang == "text" { return out; }
    for old_side in [false, true] {
        let ixs: Vec<usize> = f.rows.clone().filter(|&i| if old_side { rows[i].kind == Kind::Del } else { matches!(rows[i].kind, Kind::Add | Kind::Ctx) }).collect();
        if ixs.is_empty() { continue; }
        let mut text = String::new();
        let mut starts = vec![];
        for &i in &ixs { starts.push(text.len()); text.push_str(&rows[i].text); text.push('\n'); }
        let hl = cache.entry(f.lang).or_insert_with(|| SyntaxHighlighter::new(f.lang));
        hl.update(None, &Rope::from_str(&text), None);
        let mut per: Vec<Vec<Span>> = vec![vec![]; ixs.len()];
        for (r, st) in hl.styles(&(0..text.len()), theme) {
            let Some(color) = st.color else { continue };
            let mut li = starts.partition_point(|&s| s <= r.start) - 1;
            while li < ixs.len() && starts[li] < r.end {
                let (s, len) = (starts[li], rows[ixs[li]].text.len());
                let (a, b) = (r.start.max(s) - s, r.end.min(s + len).saturating_sub(s));
                if a < b { per[li].push((a as u32, b as u32, color)); }
                li += 1;
            }
        }
        out.extend(ixs.into_iter().zip(per.into_iter().map(Vec::into_boxed_slice)));
    }
    out
}

struct Phase { name: &'static str, secs: f32 }
const PHASES: &[Phase] = &[
    Phase { name: "warm-up", secs: 1.0 },
    Phase { name: "reading scroll, 3,000 px/s", secs: 3.0 },
    Phase { name: "hard fling, 30,000 px/s", secs: 3.0 },
    Phase { name: "random jump every frame", secs: 3.0 },
    Phase { name: "idle", secs: 3.0 },
];

struct Bench { phase: usize, since: Instant, last: Instant, cpu: f64, rng: u64, plain: usize, shown: usize, frames: gpui_kit::profiler::FrameTimingCollector }

struct DiffView {
    rows: Arc<Vec<Row>>, files: Arc<Vec<FileInfo>>, spans: Vec<Option<Box<[Span]>>>, asked: Vec<bool>,
    queue: Arc<(Mutex<Vec<usize>>, Condvar)>,
    scroll: UniformListScrollHandle, wrap: Option<ListState>, bench: Option<Bench>, started: Instant, first: bool,
}

impl DiffView {
    fn new(rows: Vec<Row>, files: Vec<FileInfo>, started: Instant, cx: &mut Context<Self>) -> Self {
        let (rows, files) = (Arc::new(rows), Arc::new(files));
        let queue = Arc::new((Mutex::new(Vec::<usize>::new()), Condvar::new()));
        let (tx, rx) = async_channel::unbounded::<(FileSpans, Duration, usize)>();
        for _ in 0..2 {
            let (rows, files, queue, tx) = (rows.clone(), files.clone(), queue.clone(), tx.clone());
            std::thread::spawn(move || {
                let theme = HighlightTheme::default_light();
                let mut cache = HashMap::new();
                loop {
                    let mut q = queue.0.lock().unwrap();
                    // Newest request first, so what is on screen now wins.
                    let ix = loop { if let Some(i) = q.pop() { break i } q = queue.1.wait(q).unwrap(); };
                    drop(q);
                    let t = Instant::now();
                    let s = highlight(&rows, &files[ix], &mut cache, &theme);
                    if tx.send_blocking((s, t.elapsed(), files[ix].rows.len())).is_err() { return }
                }
            });
        }
        cx.spawn(async move |this, cx| {
            while let Ok((spans, _, _)) = rx.recv().await {
                let ok = this.update(cx, |this, cx| { for (i, s) in spans { this.spans[i] = Some(s); } cx.notify(); });
                if ok.is_err() { return }
            }
        }).detach();
        let bench = std::env::var("BENCH").is_ok().then(|| {
            gpui_kit::profiler::set_trace_enabled(true);
            let now = Instant::now();
            Bench { phase: 0, since: now, last: now, cpu: usage().1, rng: 7, plain: 0, shown: 0, frames: gpui_kit::profiler::FrameTimingCollector::new() }
        });
        let wrap = std::env::var("WRAP").is_ok().then(|| ListState::new(rows.len(), ListAlignment::Top, px(400.)));
        Self { spans: (0..rows.len()).map(|_| None).collect(), asked: vec![false; files.len()], rows, files, queue, scroll: UniformListScrollHandle::new(), wrap, bench, started, first: true }
    }

    fn request(&mut self, visible: Range<usize>) {
        if visible.is_empty() { return }
        let (a, b) = (self.rows[visible.start].file, self.rows[visible.end - 1].file);
        // One file ahead and behind is prefetched; visible files are pushed last so they run first.
        let mut want: Vec<usize> = vec![(b + 1).min(self.files.len() - 1), a.saturating_sub(1)];
        want.extend((a..=b).rev());
        let mut q = self.queue.0.lock().unwrap();
        for f in want { if !self.asked[f] { self.asked[f] = true; q.push(f); self.queue.1.notify_one(); } }
    }

    fn row(&mut self, i: usize) -> AnyElement {
        let r = &self.rows[i];
        let wrap = self.wrap.is_some();
        if let Some(b) = &mut self.bench && self.files[r.file].lang != "text" && !matches!(r.kind, Kind::File | Kind::Hunk) {
            b.shown += 1; if self.spans[i].is_none() { b.plain += 1 }
        }
        let (bg, gutter, sign) = match r.kind {
            Kind::Add => (rgb(0xdafbe1), rgb(0xaceebb), "+"), Kind::Del => (rgb(0xffebe9), rgb(0xffcecb), "-"),
            Kind::Hunk => (rgb(0xddf4ff), rgb(0xb6e3ff), ""), Kind::File => (rgb(0xf6f8fa), rgb(0xf6f8fa), ""), Kind::Ctx => (rgb(0xffffff), rgb(0xffffff), ""),
        };
        let num = |n: u32, show: bool| div().w(px(52.)).flex_none().px_2().text_right().bg(gutter).text_color(rgb(0x59636e)).child(if show { SharedString::from(n.to_string()) } else { "".into() });
        let text = StyledText::new(r.text.clone());
        let text = match &self.spans[i] {
            Some(s) => text.with_highlights(s.iter().map(|&(a, b, c)| (a as usize..b as usize, HighlightStyle { color: Some(c), ..Default::default() }))),
            None => text,
        };
        let line = div().w_full().flex().flex_row().bg(bg).line_height(px(20.));
        let line = if wrap { line.min_h(px(20.)) } else { line.h(px(20.)).overflow_hidden().whitespace_nowrap() };
        if r.kind == Kind::File {
            return line.border_t_1().border_color(rgb(0xd1d9e0)).px_3().font_weight(FontWeight::SEMIBOLD).child(text).into_any_element();
        }
        line.child(num(r.old, matches!(r.kind, Kind::Del | Kind::Ctx))).child(num(r.new, matches!(r.kind, Kind::Add | Kind::Ctx)))
            .child(div().w(px(20.)).flex_none().text_center().child(sign))
            .child(div().flex_1().min_w_0().child(text)).into_any_element()
    }

    fn step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let total = px(self.rows.len() as f32 * 20.);
        let Some(b) = &mut self.bench else { return };
        let now = Instant::now();
        let dt = now.duration_since(b.last).as_secs_f32().min(0.05);
        b.last = now;
        if now.duration_since(b.since).as_secs_f32() > PHASES[b.phase].secs {
            report(b, window.refresh_interval(cx));
            if b.phase + 1 == PHASES.len() { cx.quit(); return }
            b.phase += 1;
            (b.since, b.cpu, b.plain, b.shown) = (now, usage().1, 0, 0);
            if PHASES[b.phase].name == "idle" {
                // Stop animating completely; wake once at the end.
                let secs = PHASES[b.phase].secs;
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(Duration::from_secs_f32(secs + 0.1)).await;
                    this.update_in(cx, |this, window, cx| this.step(window, cx)).ok();
                }).detach();
                return;
            }
        }
        let delta = match b.phase { 0 => 0., 1 => 3_000. * dt, 2 => 30_000. * dt, _ => {
            b.rng ^= b.rng << 13; b.rng ^= b.rng >> 7; b.rng ^= b.rng << 17; -1. } };
        let jump = (b.rng as usize) % self.rows.len();
        match (&self.wrap, delta < 0.) {
            (Some(l), true) => l.scroll_to(ListOffset { item_ix: jump, offset_in_item: px(0.) }),
            (Some(l), false) => l.scroll_by(px(delta)),
            (None, jumping) => {
                let h = self.scroll.0.borrow().base_handle.clone();
                let y = if jumping { px(-(jump as f32) * 20.) } else { h.offset().y - px(delta) };
                h.set_offset(point(px(0.), if -y > total - px(900.) { px(0.) } else { y }));
            }
        }
        cx.on_next_frame(window, |this, window, cx| { this.step(window, cx); cx.notify(); });
    }
}

fn report(b: &mut Bench, refresh: Option<Duration>) {
    use gpui_kit::profiler::FrameEvent;
    let (mut draw, mut total, mut gaps, mut missed, mut last) = (vec![], vec![], vec![], 0u64, None::<Instant>);
    let (mut pending, mut slow) = (None, vec![]);
    for e in b.frames.collect_unseen() {
        match e {
            FrameEvent::Draw(f) => {
                let d = ms(f.draw_duration());
                if d > 8.3 { slow.push(format!("{:.0} ms at {:.2}s", d, f.draw_start.duration_since(b.since).as_secs_f32())); }
                draw.push(d); pending = Some(f);
            }
            FrameEvent::Present(p) => {
                if let Some(f) = pending.take() {
                    if let Some(w) = f.work(p.present_start) { total.push(ms(w)); }
                    missed += f.missed_refreshes(p.present_start).unwrap_or(0);
                }
                if let Some(l) = last { gaps.push(ms(p.present_start.duration_since(l))); }
                last = Some(p.present_start);
            }
            #[allow(unreachable_patterns)]
            _ => {}
        }
    }
    let secs = b.since.elapsed().as_secs_f64();
    let (mem, cpu) = usage();
    let late = gaps.iter().filter(|g| **g > refresh.map_or(16.7, ms) * 1.5).count();
    println!("\n[{}] {:.1}s, {} frames ({:.0} fps), display {:?}", PHASES[b.phase].name, secs, draw.len(), draw.len() as f64 / secs, refresh);
    println!("  draw          {}", percentiles(draw));
    println!("  frame work    {}", percentiles(total));
    println!("  present gaps  {}  | gaps over 1.5 refreshes: {late} | refreshes missed by our work: {missed}", percentiles(gaps));
    if !slow.is_empty() { println!("  slow draws    {}", slow.join(", ")); }
    println!("  code rows drawn before highlighting: {:.2}%  | CPU {:.1}%  | memory {mem:.0} MB", 100. * b.plain as f64 / b.shown.max(1) as f64, 100. * (cpu - b.cpu) / secs);
}

impl Render for DiffView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.first {
            self.first = false;
            let t = self.started;
            cx.on_next_frame(window, move |this, window, cx| {
                println!("first frame on screen {:.0} ms after launch, memory {:.0} MB", ms(t.elapsed()), usage().0);
                if let Some(b) = &mut this.bench { b.since = Instant::now(); this.step(window, cx); }
            });
        }
        let body = if let Some(state) = self.wrap.clone() {
            let view = cx.entity();
            list(state, move |ix, _, cx| view.update(cx, |v, _| { v.request(ix..ix + 1); v.row(ix) })).size_full().into_any_element()
        } else {
            uniform_list("diff", self.rows.len(), cx.processor(|this, range: Range<usize>, _, _| {
                this.request(range.clone());
                range.map(|i| this.row(i)).collect::<Vec<_>>()
            })).track_scroll(&self.scroll).size_full().into_any_element()
        };
        div().size_full().bg(rgb(0xffffff)).text_color(rgb(0x1f2328)).font_family("Menlo").text_size(px(12.)).child(body)
    }
}

fn main() {
    let started = Instant::now();
    let mut args = std::env::args().skip(1);
    let src = std::fs::read(args.next().expect("diff file")).unwrap();
    let max = args.next().and_then(|s| s.parse().ok()).unwrap_or(usize::MAX);
    let t = Instant::now();
    let (rows, files) = parse(&String::from_utf8_lossy(&src), max);
    drop(src);
    println!("{} rows in {} files, parsed in {:.0} ms", rows.len(), files.len(), ms(t.elapsed()));
    let data = Rc::new(std::cell::RefCell::new(Some((rows, files))));
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        cx.activate(true);
        let bounds = Bounds::centered(None, size(px(1280.), px(860.)), cx);
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)),
            // GPUI drops unfocused windows to 30 fps. Right for the app, wrong while measuring.
            inactive_frame_interval: None, ..Default::default() };
        let (rows, files) = data.borrow_mut().take().unwrap();
        gpui_kit::open_window(options, cx, move |_, cx| cx.new(|cx| DiffView::new(rows, files, started, cx))).detach_and_log_err(cx);
    });
}
