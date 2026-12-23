//! What `gh agent-task view --log` prints, taken apart: what Copilot says, and the steps it took
//! with their output.
//!
//! `gh` prints for people, so this only knows the look of it: a step has a title that starts a
//! paragraph and its output right below, and everything else is prose. A line that fits nothing is
//! prose too.

/// Longer output becomes several pieces, so that one row of the list never holds too much.
const PIECE: usize = 80;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    /// The title of something it did.
    Step(String),
    /// What it wrote, or thought.
    Text(String),
    /// Output of the step with this place, or code in its prose.
    Code { step: Option<usize>, text: String },
}

/// How a title starts. What `gh` doesn't know is "Call to …".
const STEPS: [&str; 16] = [
    "Bash: ",
    "Run Bash command",
    "View ",
    "Edit: ",
    "Edit ",
    "Create: ",
    "Create ",
    "Thought",
    "Progress update",
    "Send input to Bash session",
    "Read logs from Bash session",
    "Stop Bash session",
    "Start or send input to long-running Bash session",
    "View logs from long-running Bash session",
    "Stop long-running Bash session",
    "Call to ",
];

/// Whether a line that begins a paragraph is a title. "View the results" would be prose.
fn is_title(line: &str, next: Option<&String>) -> bool {
    if line == "Run CodeQL analysis"
        || line.ends_with(" Playwright web browser")
        || (["Get ", "List ", "Search "].iter().any(|s| line.starts_with(s)) && line.ends_with(" GitHub"))
    {
        return true;
    }
    let Some(start) = STEPS.iter().find(|s| line.starts_with(**s)) else { return false };
    let rest = line[start.len()..].trim();
    match *start {
        "View " | "Edit " | "Create " => !rest.is_empty() && !rest.contains(' '),
        "Bash: " | "Edit: " | "Create: " | "Call to " => !rest.is_empty(),
        "Thought" => rest.is_empty() && next.is_none_or(|n| n.trim().is_empty()),
        _ => rest.is_empty() || rest.starts_with(':'),
    }
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Prose,
    /// Code inside of prose is further in than the prose.
    Quoted,
    /// Below the title with this place.
    Output(usize),
}

pub fn parts(lines: &[String]) -> Vec<Part> {
    let mut parts: Vec<Part> = vec![];
    let (mut mode, mut held) = (Mode::Prose, vec![]);
    let mut blank = true;
    for (i, line) in lines.iter().enumerate() {
        if line.trim().is_empty() {
            if mode == Mode::Prose {
                put(&mut parts, mode, &mut held);
            } else {
                held.push("");
            }
            blank = true;
            continue;
        }
        if blank && indent(line) == 0 && is_title(line, lines.get(i + 1)) {
            put(&mut parts, mode, &mut held);
            parts.push(Part::Step(line.trim_end().into()));
            // Output follows at once, prose after an empty line.
            let below = lines.get(i + 1).is_some_and(|n| !n.trim().is_empty());
            mode = if below { Mode::Output(parts.len() - 1) } else { Mode::Prose };
            blank = false;
            continue;
        }
        let next = match mode {
            // `gh` cuts the space in front of the first line of whatever it prints.
            Mode::Output(_) if !blank || indent(line) >= 2 => mode,
            _ if indent(line) >= 4 => Mode::Quoted,
            _ => Mode::Prose,
        };
        if next != mode {
            put(&mut parts, mode, &mut held);
            mode = next;
        }
        held.push(line);
        blank = false;
    }
    put(&mut parts, mode, &mut held);
    parts
}

fn put(parts: &mut Vec<Part>, mode: Mode, held: &mut Vec<&str>) {
    while held.last().is_some_and(|l| l.trim().is_empty()) {
        held.pop();
    }
    if held.is_empty() {
        return;
    }
    let least = held.iter().map(|l| (indent(l), l)).filter(|(n, l)| *n > 0 && !l.is_empty()).map(|(n, _)| n).min();
    let cut = least.unwrap_or(0).min(if mode == Mode::Prose { 2 } else { 4 });
    let clean: Vec<&str> = held.iter().map(|l| &l[indent(l).min(cut)..]).collect();
    match mode {
        Mode::Prose => parts.push(Part::Text(clean.join("\n"))),
        Mode::Quoted => parts.extend(pieces(None, &clean)),
        Mode::Output(step) => parts.extend(pieces(Some(step), &clean)),
    }
    held.clear();
}

fn pieces<'a>(step: Option<usize>, lines: &'a [&'a str]) -> impl Iterator<Item = Part> + 'a {
    lines.chunks(PIECE).map(move |some| Part::Code { step, text: some.join("\n") })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Vec<Part> {
        parts(&text.lines().map(String::from).collect::<Vec<_>>())
    }

    #[test]
    fn takes_steps_and_prose_apart() {
        let log = "I'll look at the code first.\n  It wraps here.\n\nBash: List the files\n$ ls\n    Cargo.toml\n\n    src\n\n\
                   View src/main.rs\nfn main() {\n        todo!()\n    }\n\nThought\n\nThat is empty.\n\n    let quoted = 1;\n\n\
                   View the results in the pull request.\n\nEdit: src/main.rs\n- a\n    + b\n\nDone.";
        let code = |step, text: &str| Part::Code { step, text: text.into() };
        assert_eq!(
            read(log),
            [
                Part::Text("I'll look at the code first.\nIt wraps here.".into()),
                Part::Step("Bash: List the files".into()),
                code(Some(1), "$ ls\nCargo.toml\n\nsrc"),
                Part::Step("View src/main.rs".into()),
                code(Some(3), "fn main() {\n    todo!()\n}"),
                Part::Step("Thought".into()),
                Part::Text("That is empty.".into()),
                code(None, "let quoted = 1;"),
                Part::Text("View the results in the pull request.".into()),
                Part::Step("Edit: src/main.rs".into()),
                code(Some(9), "- a\n+ b"),
                Part::Text("Done.".into()),
            ]
        );
    }

    #[test]
    fn long_output_comes_in_pieces() {
        let log = format!("Bash: Count\n{}", "    1\n".repeat(200));
        let parts = read(&log);
        assert_eq!(parts.len(), 4);
        assert!(matches!(&parts[3], Part::Code { step: Some(0), text } if text.lines().count() == 40));
        assert!(read("").is_empty() && read("\n\n").is_empty());
    }

    #[test]
    fn a_growing_log_only_changes_at_its_end() {
        let log = "Hello.\n\nBash: List\n$ ls\n    a\n    b\n\nDone.";
        let lines: Vec<String> = log.lines().map(String::from).collect();
        for n in 1..lines.len() {
            let (now, later) = (parts(&lines[..n]), parts(&lines[..n + 1]));
            let same = now.iter().zip(&later).take_while(|(a, b)| a == b).count();
            assert!(same + 1 >= now.len(), "{n}: {now:?} {later:?}");
        }
    }
}
