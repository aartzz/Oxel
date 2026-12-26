//! Reading a job's log: which step a line belongs to, folded groups, errors, and terminal colors.

use std::ops::Range;

use github::actions::Step;
use ui::time;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Plain,
    /// The head of lines that fold away.
    Group,
    Error,
    Warning,
    Notice,
    Debug,
    Command,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// Where its text is, without time and marker.
    text: Range<u32>,
    /// How long the time in front of it is. It ends one byte before the line's marker or text.
    stamp: Option<u32>,
    pub kind: Kind,
    /// The line that heads its group.
    pub group: Option<u32>,
}

#[derive(Debug, Clone, Default)]
pub struct Log {
    raw: String,
    pub lines: Vec<Line>,
    /// The lines of each step, in the order of the steps given.
    pub steps: Vec<Range<usize>>,
}

const MARKERS: [(&str, Kind); 7] = [
    ("##[group]", Kind::Group),
    ("##[error]", Kind::Error),
    ("##[warning]", Kind::Warning),
    ("##[notice]", Kind::Notice),
    ("##[debug]", Kind::Debug),
    ("##[command]", Kind::Command),
    ("[command]", Kind::Command),
];

/// The length of a time such as `2026-12-23T03:11:27.2984615Z` at the start.
fn stamp_len(line: &str) -> Option<usize> {
    let b = line.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[10] != b'T' || b[13] != b':' {
        return None;
    }
    let end = b.iter().take(40).position(|c| *c == b'Z')?;
    b[..end].iter().all(|c| c.is_ascii_digit() || b"-T:.".contains(c)).then_some(end + 1)
}

/// Finds the step a line belongs to. GitHub's log doesn't say, but it says when lines and steps
/// started, and how a step begins.
struct Steps<'a> {
    steps: &'a [Step],
    now: usize,
}

impl Steps<'_> {
    fn next(&self) -> Option<(usize, i64)> {
        let rest = self.steps.iter().enumerate().skip(self.now + 1);
        // Skipped steps print nothing.
        rest.filter(|(_, s)| s.conclusion.as_deref() != Some("skipped"))
            .find_map(|(i, s)| Some((i, time::parse(s.started_at.as_deref()?)?)))
    }

    fn advance(&mut self, at: i64, text: &str) {
        while let Some((next, starts)) = self.next() {
            let over = self.steps[self.now].completed_at.as_deref().and_then(time::parse).is_none_or(|end| at > end);
            let name = &self.steps[next].name;
            let begins = match text.strip_prefix("##[group]") {
                Some(head) if name.starts_with("Run ") => head.trim_end() == name.trim_end(),
                Some(head) => head.starts_with("Run "),
                None if name.starts_with("Post ") => text.starts_with("Post job cleanup"),
                None => name == "Complete job" && text.starts_with("Cleaning up orphan processes"),
            };
            if starts > at || !(begins || over) {
                return;
            }
            self.now = next;
            if begins {
                return;
            }
        }
    }
}

impl Log {
    pub fn parse(raw: String, steps: &[Step]) -> Self {
        let mut lines: Vec<Line> = Vec::new();
        let mut ranges = vec![0..0; steps.len().max(1)];
        let mut finder = Steps { steps, now: 0 };
        let (mut group, mut inside, mut last) = (None, 0_u32, 0);
        let start = if raw.starts_with('\u{feff}') { '\u{feff}'.len_utf8() } else { 0 };
        let mut at = start;
        for line in raw[start..].split_inclusive('\n') {
            let begin = at;
            at += line.len();
            let line = line.trim_end_matches(['\n', '\r']);
            let stamp = stamp_len(line);
            // Not `+ 1`: an empty line may end right after its time, or a non-space char may follow.
            let skip = stamp.map_or(0, |n| if line.as_bytes().get(n) == Some(&b' ') { n + 1 } else { n });
            let text = &line[skip..];
            if let Some(n) = stamp
                && let Some(now) = time::parse(&line[..n])
            {
                last = now;
            }
            // The steps inside of a composite action start like steps of the job.
            if inside == 0 && !steps.is_empty() {
                let before = finder.now;
                finder.advance(last, text);
                if finder.now != before {
                    group = None;
                    for range in &mut ranges[before + 1..=finder.now] {
                        *range = lines.len()..lines.len();
                    }
                }
            }
            if text.starts_with("##[start-action") {
                inside += 1;
                continue;
            }
            if text.starts_with("##[end-action") {
                inside = inside.saturating_sub(1);
                continue;
            }
            if text.starts_with("##[endgroup]") {
                group = None;
                continue;
            }
            let (marker, kind) = MARKERS.iter().find(|(m, _)| text.starts_with(m)).unwrap_or(&("", Kind::Plain));
            if *kind == Kind::Group {
                group = None;
            }
            let from = (begin + skip + marker.len()) as u32;
            let to = (begin + line.len()) as u32;
            lines.push(Line { text: from..to, stamp: stamp.map(|n| n as u32), kind: *kind, group });
            if *kind == Kind::Group {
                group = Some(lines.len() as u32 - 1);
            }
            ranges[finder.now].end = lines.len();
        }
        Self { raw, lines, steps: ranges }
    }

    /// This log with one more step, put at `at` among the steps. While a job runs its log
    /// comes in pieces. Lines after the new ones get other numbers: `steps` says where they are.
    pub fn with_step(&self, at: usize, text: &str) -> Self {
        let mut piece = Self::parse(text.to_string(), &[]);
        let mut raw = String::with_capacity(self.raw.len() + piece.raw.len() + 1);
        raw.push_str(&self.raw);
        if !raw.is_empty() && !raw.ends_with('\n') {
            raw.push('\n');
        }
        let offset = raw.len() as u32;
        raw.push_str(&piece.raw);

        let first = self.steps.get(at).map_or(self.lines.len(), |r| r.start);
        let count = piece.lines.len();
        for line in &mut piece.lines {
            line.text = line.text.start + offset..line.text.end + offset;
            line.group = line.group.map(|g| g + first as u32);
        }
        let mut lines = self.lines.clone();
        for line in &mut lines[first..] {
            line.group = line.group.map(|g| g + count as u32);
        }
        lines.splice(first..first, piece.lines);
        let mut steps = self.steps.clone();
        steps[at..].iter_mut().for_each(|r| *r = r.start + count..r.end + count);
        steps.insert(at, first..first + count);
        Self { raw, lines, steps }
    }

    /// A line as it was printed, colors included.
    pub fn text(&self, line: usize) -> &str {
        let range = &self.lines[line].text;
        &self.raw[range.start as usize..range.end as usize]
    }

    /// `03:11:27`, in UTC like the rest of the log.
    pub fn clock(&self, line: usize) -> Option<&str> {
        let line = &self.lines[line];
        let before = &self.raw[..line.text.start as usize];
        let stamp = before.rfind('\n').map_or(before, |i| &before[i + 1..]).trim_start_matches('\u{feff}');
        line.stamp.and_then(|_| stamp.get(11..19))
    }

    /// Lines with `needle` in what is shown, whatever the case.
    pub fn find(&self, needle: &str) -> Vec<usize> {
        let needle = needle.to_lowercase();
        if needle.is_empty() {
            return vec![];
        }
        let has = |i: &usize| plain(self.text(*i)).to_lowercase().contains(&needle);
        (0..self.lines.len()).filter(has).collect()
    }

    /// Everything, or one step, without colors and times.
    pub fn copy(&self, lines: Range<usize>) -> String {
        let mut out = String::new();
        for i in lines {
            out.push_str(&plain(self.text(i)));
            out.push('\n');
        }
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    /// One of the terminal's 16 colors.
    Named(u8),
    /// `0xRRGGBB`
    Rgb(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Paint {
    pub ink: Option<Ink>,
    pub ground: Option<Ink>,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
}

/// One of the 256 colors of a terminal.
fn indexed(n: u8) -> Ink {
    match n {
        0..=15 => Ink::Named(n),
        16..=231 => {
            let level = |n: u8| if n == 0 { 0 } else { 55 + 40 * u32::from(n) };
            let n = n - 16;
            Ink::Rgb(level(n / 36) << 16 | level(n / 6 % 6) << 8 | level(n % 6))
        }
        _ => Ink::Rgb((8 + 10 * u32::from(n - 232)) * 0x01_01_01),
    }
}

impl Paint {
    /// Takes in the numbers of a `ESC [ … m`.
    fn change(&mut self, codes: &str) {
        let mut codes = codes.split([';', ':']).map(|c| c.parse::<u16>().unwrap_or(0));
        while let Some(code) = codes.next() {
            let mut extended = || match codes.next()? {
                5 => Some(indexed(codes.next()? as u8)),
                2 => {
                    let mut part = || Some(u32::from(codes.next()?.min(255)));
                    Some(Ink::Rgb(part()? << 16 | part()? << 8 | part()?))
                }
                _ => None,
            };
            match code {
                0 => *self = Self::default(),
                1 => self.bold = true,
                2 => self.dim = true,
                3 => self.italic = true,
                4 => self.underline = true,
                22 => (self.bold, self.dim) = (false, false),
                23 => self.italic = false,
                24 => self.underline = false,
                30..=37 => self.ink = Some(Ink::Named(code as u8 - 30)),
                38 => self.ink = extended(),
                39 => self.ink = None,
                40..=47 => self.ground = Some(Ink::Named(code as u8 - 40)),
                48 => self.ground = extended(),
                49 => self.ground = None,
                90..=97 => self.ink = Some(Ink::Named(code as u8 - 82)),
                100..=107 => self.ground = Some(Ink::Named(code as u8 - 92)),
                _ => {}
            }
        }
    }
}

/// The length of the escape sequence at the start, and the codes if it changes colors.
fn escape(text: &str) -> (usize, Option<&str>) {
    let b = text.as_bytes();
    match b.get(1) {
        Some(b'[') => match b[2..].iter().position(|c| (0x40..=0x7e).contains(c)) {
            Some(n) => (n + 3, (b[n + 2] == b'm').then(|| &text[2..n + 2])),
            None => (text.len(), None),
        },
        // Titles and links. They end with a bell or `ESC \`.
        Some(b']') => match b[2..].iter().position(|c| *c == 7 || *c == 0x1b) {
            Some(n) if b[n + 2] == 7 => (n + 3, None),
            Some(n) => ((n + 4).min(text.len()), None),
            None => (text.len(), None),
        },
        _ => (1, None),
    }
}

/// The text to show, and how to paint parts of it.
pub fn spans(text: &str) -> (String, Vec<(Range<usize>, Paint)>) {
    let mut out = String::with_capacity(text.len());
    let mut spans: Vec<(Range<usize>, Paint)> = vec![];
    let (mut paint, mut from) = (Paint::default(), 0);
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == '\u{1b}' {
            let (len, codes) = escape(rest);
            if let Some(codes) = codes {
                if paint != Paint::default() && from < out.len() {
                    spans.push((from..out.len(), paint));
                }
                from = out.len();
                paint.change(codes);
            }
            // An unknown sequence can end inside of a character.
            rest = &rest[rest.ceil_char_boundary(len)..];
            continue;
        }
        match c {
            '\t' => out.push_str("    "),
            c if c.is_control() => {}
            c => out.push(c),
        }
        rest = &rest[c.len_utf8()..];
    }
    if paint != Paint::default() && from < out.len() {
        spans.push((from..out.len(), paint));
    }
    (out, spans)
}

pub fn plain(text: &str) -> String {
    spans(text).0
}

/// Web addresses in a line.
pub fn links(text: &str) -> Vec<Range<usize>> {
    let mut found = vec![];
    let mut from = 0;
    while let Some(at) = text[from..].find("http").map(|i| i + from) {
        let rest = &text[at..];
        if !rest.starts_with("https://") && !rest.starts_with("http://") {
            from = at + 4;
            continue;
        }
        let end = rest.find(|c: char| c.is_whitespace() || "\"'`<>|".contains(c)).unwrap_or(rest.len());
        let mut link = rest[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ']', '}']);
        // A bracket belongs to the address only if it opens there too.
        while link.ends_with(')') && link.matches(')').count() > link.matches('(').count() {
            link = &link[..link.len() - 1];
        }
        if link.len() > "https://".len() {
            found.push(at..at + link.len());
        }
        from = at + end.max(4);
    }
    found
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn step(name: &str, from: u32, to: u32) -> Step {
        let at = |s: u32| Some(format!("2026-12-23T03:11:{s:02}Z"));
        Step { name: name.into(), started_at: at(from), completed_at: at(to), ..Default::default() }
    }

    fn texts(log: &Log, step: usize) -> Vec<&str> {
        log.steps[step].clone().map(|i| log.text(i)).collect()
    }

    const LOG: &str = "\u{feff}2026-12-23T03:11:27.2984615Z Current runner version: '2.338.2'
2026-12-23T03:11:28.1000000Z Complete job name: check
2026-12-23T03:11:28.5148907Z ##[group]Run actions/checkout@v5
2026-12-23T03:11:28.5148908Z with:
2026-12-23T03:11:28.5160900Z ##[endgroup]
2026-12-23T03:11:28.6206164Z [command]/usr/bin/git version
2026-12-23T03:11:29.1000000Z ##[group]Run cargo test
2026-12-23T03:11:29.1000001Z \u{1b}[36;1mcargo test\u{1b}[0m
2026-12-23T03:11:29.1000002Z ##[endgroup]
2026-12-23T03:11:29.2000000Z ##[start-action display=Inner;id=x]
2026-12-23T03:11:29.2000001Z ##[group]Run inner thing
2026-12-23T03:11:29.2000002Z ##[endgroup]
2026-12-23T03:11:29.2000003Z ##[end-action id=x;outcome=success]
not stamped
2026-12-23T03:11:40.0000000Z ##[error]Process completed with exit code 101.
2026-12-23T03:11:40.1000000Z Post job cleanup.
2026-12-23T03:11:41.0000000Z
2026-12-23T03:11:41.5000000Z Cleaning up orphan processes
";

    #[test]
    fn lines_find_their_step() {
        let mut skipped = step("Upload", 40, 40);
        skipped.conclusion = Some("skipped".into());
        let steps = [
            step("Set up job", 27, 28),
            step("Run actions/checkout@v5", 28, 29),
            step("Test", 29, 40),
            skipped,
            step("Post Run actions/checkout@v5", 40, 41),
            step("Complete job", 41, 41),
        ];
        let log = Log::parse(LOG.into(), &steps);
        assert_eq!(texts(&log, 0), ["Current runner version: '2.338.2'", "Complete job name: check"]);
        assert_eq!(texts(&log, 1), ["Run actions/checkout@v5", "with:", "/usr/bin/git version"]);
        assert_eq!(
            texts(&log, 2)[..2].iter().map(|t| plain(t)).collect::<Vec<_>>(),
            ["Run cargo test".to_string(), "cargo test".into()]
        );
        assert_eq!(texts(&log, 2)[2..], ["Run inner thing", "not stamped", "Process completed with exit code 101."]);
        assert!(texts(&log, 3).is_empty());
        assert_eq!(texts(&log, 4), ["Post job cleanup.", ""]);
        assert_eq!(texts(&log, 5), ["Cleaning up orphan processes"]);
        // Nothing is lost or listed twice.
        assert_eq!(log.steps.iter().map(ExactSizeIterator::len).sum::<usize>(), log.lines.len());
        assert!(log.steps.windows(2).all(|w| w[0].end <= w[1].start));
    }

    #[test]
    fn steps_without_a_greeting_go_by_the_clock() {
        let steps = [step("Set up job", 1, 2), step("Build image", 5, 9), step("Complete job", 9, 9)];
        let raw = "2026-12-23T03:11:01Z a\n2026-12-23T03:11:05Z b\n2026-12-23T03:11:09Z c\n";
        let log = Log::parse(raw.into(), &steps);
        assert_eq!((texts(&log, 0), texts(&log, 1)), (vec!["a"], vec!["b", "c"]));
    }

    #[test]
    fn a_log_in_pieces() {
        let piece = |n: u32| {
            format!(
                "\u{feff}2026-12-23T03:11:0{n}.1Z ##[group]Run {n}\n2026-12-23T03:11:0{n}.2Z inside {n}\n\
                 2026-12-23T03:11:0{n}.3Z ##[endgroup]\n2026-12-23T03:11:0{n}.4Z after {n}"
            )
        };
        // The third step first, then the ones around it.
        let log = Log::default().with_step(0, &piece(3)).with_step(1, &piece(5)).with_step(0, &piece(1));
        assert_eq!(log.steps, [0..3, 3..6, 6..9]);
        for (step, n) in [1, 3, 5].into_iter().enumerate() {
            assert_eq!(texts(&log, step), [format!("Run {n}"), format!("inside {n}"), format!("after {n}")]);
            let first = log.steps[step].start;
            assert_eq!(log.lines[first + 1].group, Some(first as u32));
            assert_eq!((log.lines[first].group, log.lines[first + 2].group), (None, None));
            assert_eq!(log.clock(first).unwrap(), format!("03:11:0{n}"));
        }
        assert_eq!(log.find("inside"), [1, 4, 7]);
        // A step that printed nothing.
        let log = log.with_step(1, "");
        assert_eq!((log.steps.len(), log.steps[1].len(), texts(&log, 2)[0]), (4, 0, "Run 3"));
    }

    #[test]
    fn groups_and_kinds() {
        let log = Log::parse(LOG.into(), &[]);
        assert_eq!((log.steps.len(), log.steps[0].clone()), (1, 0..log.lines.len()));
        let at =
            |text: &str| log.lines.iter().position(|l| log.raw[l.text.start as usize..].starts_with(text)).unwrap();
        let head = at("Run actions");
        assert_eq!(log.lines[head].kind, Kind::Group);
        assert_eq!(log.lines[at("with:")].group, Some(head as u32));
        assert_eq!((log.lines[at("/usr/bin")].kind, log.lines[at("/usr/bin")].group), (Kind::Command, None));
        assert_eq!(log.lines[at("Process completed")].kind, Kind::Error);
        assert_eq!(log.clock(0), Some("03:11:27"));
        assert_eq!(log.clock(at("not stamped")), None);
        assert_eq!(log.find("CARGO TEST"), [at("Run cargo"), at("Run cargo") + 1]);
    }

    #[test]
    fn odd_logs_do_not_break() {
        for raw in
            ["", "\n", "\u{feff}", "2026-12-23T03:11:27.2Z", "2026-12-23T03:11:27.2Z \r\n", "ä2026-", "##[group]"]
        {
            let log = Log::parse(raw.into(), &[step("Set up job", 27, 28)]);
            for i in 0..log.lines.len() {
                let _ = (plain(log.text(i)), log.clock(i));
            }
        }
        for text in [
            "\u{1b}",
            "\u{1b}[",
            "\u{1b}[31",
            "\u{1b}]8;;x",
            "\u{1b}ä",
            "\u{1b}]0;t\u{1b}",
            "\u{1b}[38;5m",
            "\u{1b}[38;2;1mx",
        ] {
            let _ = spans(text);
        }
    }

    #[test]
    fn terminal_colors() {
        let (text, painted) =
            spans("a \u{1b}[1;31mred\u{1b}[22m thin\u{1b}[0m \u{1b}[38;5;208mo\u{1b}[48;2;1;2;3mb\u{1b}[m\tz\u{1b}[K");
        assert_eq!(text, "a red thin ob    z");
        let red = Paint { ink: Some(Ink::Named(1)), ..Default::default() };
        let orange = Paint { ink: Some(Ink::Rgb(0xff8700)), ..Default::default() };
        assert_eq!(
            painted,
            [
                (2..5, Paint { bold: true, ..red }),
                (5..10, red),
                (11..12, orange),
                (12..13, Paint { ground: Some(Ink::Rgb(0x01_02_03)), ..orange }),
            ]
        );
        assert_eq!(plain("\u{1b}]8;;https://x\u{7}link\u{1b}]8;;\u{1b}\\!"), "link!");
        assert_eq!(indexed(244), Ink::Rgb(0x80_80_80));
    }

    #[test]
    fn addresses_in_text() {
        let found = |text: &'static str| links(text).into_iter().map(|r| &text[r]).collect::<Vec<_>>();
        assert_eq!(found("see https://a.b/c, or (http://d.e/f)."), ["https://a.b/c", "http://d.e/f"]);
        assert_eq!(found("https://a.b/c_(d) httpd https:// \"https://q.r\""), ["https://a.b/c_(d)", "https://q.r"]);
    }

    #[test]
    fn long_logs_are_read_quickly() {
        let raw: String = (0..100_000).map(|i| format!("2026-12-23T03:11:27.{i:07}Z line {i}\n")).collect();
        let start = std::time::Instant::now();
        let log = Log::parse(raw, &[step("Set up job", 27, 28), step("Test", 27, 59)]);
        assert_eq!((log.lines.len(), log.find("line 99999")), (100_000, vec![99_999]));
        assert!(start.elapsed().as_secs() < 5);
    }

    #[test]
    fn multibyte_char_right_after_timestamp_does_not_panic() {
        let log = Log::parse("2026-12-23T03:11:27Z🚀hello\n".into(), &[]);
        assert_eq!(log.lines.len(), 1);
        assert_eq!(log.text(0), "🚀hello");
    }

    #[test]
    fn random_logs_never_panic_or_hang() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut state = 0xd1b5_4a32_d192_ed03_u64;
            let mut next = || {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state
            };
            let pieces = [
                "\u{feff}",
                "2026-12-23T03:11:27.2984615Z ",
                "2026-12-23T03:11:27Z",
                "2026-12-23T03:11:27Zé",
                "2026-12-23T03:11:27Z🚀",
                "9999-99-99T99:99:99Z ",
                "2026-12-23T03:11:",
                "##[group]",
                "##[endgroup]",
                "##[error]",
                "##[warning]",
                "##[notice]",
                "##[debug]",
                "##[command]",
                "[command]",
                "##[start-action x]",
                "##[end-action x]",
                "\u{1b}[31m",
                "\u{1b}[38;2;255;0;128m",
                "\u{1b}[38;5;200m",
                "\u{1b}[99999;99999;99999m",
                "\u{1b}[",
                "\u{1b}[31",
                "\u{1b}[31é",
                "\u{1b}]8;;https://a.b\u{7}",
                "\u{1b}]8;;\u{1b}\\",
                "\u{1b}]8;;\u{1b}é",
                "\u{1b}]8;;",
                "\u{1b}",
                "\u{1b}é",
                "https://example.com/a(b))",
                "http://x",
                "https://é🚀/a)",
                "é",
                "🚀",
                "日本語",
                "\t",
                "\r\n",
                "\n",
                "\0",
            ];
            let steps = [step("Set up job", 27, 28), step("Run test", 28, 40)];
            let mut buf = String::new();
            for i in 0..300 {
                buf.clear();
                let count = (next() % 50) as usize + 1;
                for _ in 0..count {
                    buf.push_str(pieces[(next() as usize) % pieces.len()]);
                }
                if i % 60 == 0 {
                    buf.push_str(&"\u{1b}[31mé🚀".repeat(1_000));
                    buf.push('\n');
                }
                let log = Log::parse(buf.clone(), &steps);
                for idx in 0..log.lines.len() {
                    let line = log.text(idx);
                    let _ = log.clock(idx);
                    let (out, painted) = spans(line);
                    for (r, _) in painted {
                        let _ = &out[r];
                    }
                    for r in links(line) {
                        let _ = &line[r];
                    }
                }
                let _ = log.find("é");
                let _ = log.copy(0..log.lines.len().min(4));
                if i % 25 == 0 {
                    let _ = log.with_step(0, &buf);
                }
            }
            let _ = tx.send(());
        });
        rx.recv_timeout(std::time::Duration::from_secs(4)).expect("log random run timed out or panicked");
    }
}
