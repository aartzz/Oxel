//! Slash commands: `/table`, `/code` and others at the start of a line, and saved replies.

use std::ops::Range;

/// What a command offers comes from its name and from what is typed after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Alert,
    Code,
    Details,
    Duplicate,
    Reply,
    Table,
    TaskList,
    Template,
}

const COMMANDS: [(Command, &str, &str); 8] = [
    (Command::Table, "table", "Rows and columns"),
    (Command::Code, "code", "A block in a language"),
    (Command::Details, "details", "A section that folds"),
    (Command::TaskList, "tasklist", "Boxes to check"),
    (Command::Alert, "alert", "Note, tip, warning"),
    (Command::Reply, "reply", "One of your saved replies"),
    (Command::Template, "template", "From this repository"),
    (Command::Duplicate, "duplicate", "Of another issue"),
];

const ALERTS: [(&str, &str); 5] = [
    ("Note", "Useful to know"),
    ("Tip", "Helps to do it better"),
    ("Important", "Needed to succeed"),
    ("Warning", "Needs attention now"),
    ("Caution", "What could go wrong"),
];

const LANGUAGES: [&str; 28] = [
    "bash",
    "c",
    "cpp",
    "csharp",
    "css",
    "diff",
    "dockerfile",
    "go",
    "graphql",
    "html",
    "java",
    "javascript",
    "json",
    "kotlin",
    "lua",
    "markdown",
    "mermaid",
    "php",
    "python",
    "ruby",
    "rust",
    "sql",
    "swift",
    "toml",
    "tsx",
    "typescript",
    "yaml",
    "zig",
];

/// The largest table that `/table` makes.
const MOST: (usize, usize) = (50, 20);

/// A command that is being typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slash {
    /// From the slash to the cursor.
    pub range: Range<usize>,
    /// `None` while its name isn't complete.
    pub command: Option<Command>,
    pub query: String,
}

/// One thing to choose in the menu.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    pub label: String,
    pub detail: String,
    /// What takes the place of the command.
    pub insert: String,
    /// What is selected in it afterwards. Without it, the cursor comes after it.
    pub select: Option<Range<usize>>,
}

impl Choice {
    fn new(label: impl Into<String>, detail: impl Into<String>, insert: impl Into<String>) -> Self {
        Self { label: label.into(), detail: detail.into(), insert: insert.into(), select: None }
    }

    fn select(mut self, what: &str) -> Self {
        self.select = self.insert.find(what).map(|at| at..at + what.len());
        self
    }

    fn cursor(mut self, at: usize) -> Self {
        self.select = Some(at..at);
        self
    }
}

/// Whether a place in the text is inside a block of code, where a slash is only a slash.
pub fn in_code(text: &str, at: usize) -> bool {
    text[..at].lines().filter(|line| line.trim_start().starts_with("```")).count() % 2 == 1
}

pub fn detect(text: &str, cursor: usize) -> Option<Slash> {
    let cursor = text.floor_char_boundary(cursor.min(text.len()));
    let start = text[..cursor].rfind('\n').map_or(0, |i| i + 1);
    let typed = text[start..cursor].strip_prefix('/')?;
    if !matches!(text[cursor..].chars().next(), None | Some('\n')) || in_code(text, start) {
        return None;
    }
    let (command, query) = match typed.split_once(' ') {
        Some((name, query)) => (Some(COMMANDS.iter().find(|c| c.1 == name)?.0), query.trim()),
        None => (None, typed),
    };
    Some(Slash { range: start..cursor, command, query: query.to_lowercase() })
}

/// The commands whose names begin with what was typed. Some of them ask for more.
pub fn commands(query: &str) -> Vec<Choice> {
    let found = COMMANDS.iter().filter(|c| c.1.starts_with(query));
    let choice = |&(command, name, about): &(Command, &str, &str)| match command {
        Command::Details => Choice::new(
            format!("/{name}"),
            about,
            "<details>\n<summary>Details</summary>\n\nHidden until someone opens it.\n\n</details>\n",
        )
        .select("Hidden until someone opens it."),
        Command::TaskList => Choice::new(format!("/{name}"), about, "- [ ] "),
        _ => Choice::new(format!("/{name}"), about, format!("/{name} ")),
    };
    found.map(choice).collect()
}

/// Whether choosing it only goes on to the next question.
pub fn goes_on(choice: &Choice) -> bool {
    COMMANDS.iter().any(|c| choice.insert.strip_prefix('/').and_then(|i| i.strip_suffix(' ')) == Some(c.1))
}

fn table(rows: usize, columns: usize) -> Choice {
    let line = |cell: &dyn Fn(usize) -> String| {
        let cells: Vec<_> = (1..=columns).map(cell).collect();
        format!("| {} |\n", cells.join(" | "))
    };
    let mut text = line(&|n| format!("Column {n}")) + &line(&|_| "---".into());
    for _ in 0..rows {
        text += &line(&|_| "   ".into());
    }
    let count = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
    Choice::new(format!("{} and {}", count(rows, "row"), count(columns, "column")), "", text).select("Column 1")
}

pub fn tables(query: &str) -> Vec<Choice> {
    let mut numbers = query.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse::<usize>().ok());
    match (numbers.next(), numbers.next()) {
        (Some(rows), Some(columns)) => vec![table(rows.clamp(1, MOST.0), columns.clamp(1, MOST.1))],
        (Some(rows), None) => (2..=5).map(|columns| table(rows.clamp(1, MOST.0), columns)).collect(),
        _ => [(2, 2), (3, 2), (3, 3), (5, 3), (5, 5)].into_iter().map(|(rows, columns)| table(rows, columns)).collect(),
    }
}

pub fn code(query: &str) -> Vec<Choice> {
    let block = |language: &str| {
        let open = format!("```{language}\n");
        Choice::new(language, "", format!("{open}\n```\n")).cursor(open.len())
    };
    let mut found: Vec<_> = LANGUAGES.iter().filter(|l| l.starts_with(query)).map(|l| block(l)).collect();
    // GitHub knows hundreds more.
    if found.is_empty() && !query.contains(char::is_whitespace) && !query.contains('`') {
        found.push(block(query));
    }
    found
}

pub fn alerts(query: &str) -> Vec<Choice> {
    let found = ALERTS.iter().filter(|(name, _)| name.to_lowercase().starts_with(query));
    found.map(|(name, about)| Choice::new(*name, *about, format!("> [!{}]\n> ", name.to_uppercase()))).collect()
}

/// What a saved reply can stand for. Unknown ones stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct About {
    pub repo: String,
    pub author: Option<String>,
    pub number: Option<u64>,
}

impl About {
    fn fill(&self, text: &str) -> String {
        let mut out = text.replace("{repo}", &self.repo);
        if let Some(author) = &self.author {
            out = out.replace("{author}", author);
        }
        if let Some(number) = self.number {
            out = out.replace("{number}", &number.to_string());
        }
        out
    }
}

/// `own` are from the settings file. Only they have placeholders: on github.com the same text
/// would be sent as it is.
pub fn replies(query: &str, github: &[(String, String)], own: &[(String, String)], about: &About) -> Vec<Choice> {
    let fits = |title: &str| {
        let title = title.to_lowercase();
        query.split_whitespace().all(|word| title.contains(word))
    };
    let own = own.iter().map(|(title, body)| (title, about.fill(body), "Settings file"));
    let github = github.iter().map(|(title, body)| (title, body.clone(), "github.com"));
    own.chain(github).filter(|r| fits(r.0)).map(|(title, body, from)| Choice::new(title, from, body)).collect()
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn at_end(text: &str) -> Option<Slash> {
        detect(text, text.len())
    }

    #[test]
    fn a_command_starts_a_line() {
        assert_eq!(at_end("Hi\n/ta"), Some(Slash { range: 3..6, command: None, query: "ta".into() }));
        assert_eq!(
            at_end("/table 3x4"),
            Some(Slash { range: 0..10, command: Some(Command::Table), query: "3x4".into() })
        );
        assert_eq!(at_end("and/or"), None);
        assert_eq!(at_end("/nothing here"), None);
        assert_eq!(at_end("```\n/table"), None);
        assert_eq!(detect("/table and more", 6), None);
        assert!(at_end("```\nx\n```\n/table").is_some());
        assert!(commands("usr/bin").is_empty());
    }

    #[test]
    fn commands_are_found_by_their_first_letters() {
        let names = |query| commands(query).into_iter().map(|c| c.label).collect::<Vec<_>>();
        assert_eq!(names("ta"), ["/table", "/tasklist"]);
        assert_eq!(names("").len(), COMMANDS.len());
        assert!(goes_on(&commands("table")[0]));
        assert!(!goes_on(&commands("tasklist")[0]));
    }

    #[test]
    fn tables_have_the_rows_and_columns_that_were_asked_for() {
        let table = &tables("1x2")[0];
        assert_eq!(table.label, "1 row and 2 columns");
        assert_eq!(table.insert, "| Column 1 | Column 2 |\n| --- | --- |\n|     |     |\n");
        assert_eq!(&table.insert[table.select.clone().unwrap()], "Column 1");
        assert_eq!(tables("900 900")[0].insert.lines().count(), MOST.0 + 2);
        assert_eq!(tables("4").len(), 4);
        assert_eq!(tables("").len(), 5);
    }

    #[test]
    fn code_takes_languages_that_are_not_listed() {
        let found = code("rus");
        assert_eq!((found.len(), &*found[0].insert), (1, "```rust\n\n```\n"));
        assert_eq!(found[0].select, Some(8..8));
        assert_eq!(code("cobol")[0].insert, "```cobol\n\n```\n");
        assert_eq!(alerts("wa")[0].insert, "> [!WARNING]\n> ");
    }

    #[test]
    fn only_replies_from_the_settings_have_placeholders() {
        let one = |title: &str, body: &str| (title.to_string(), body.to_string());
        let github = [one("Thanks", "Thanks {author}")];
        let own = [one("Thank you", "Hi @{author}, see {repo}#{number}")];
        let mut about = About { repo: "a/b".into(), author: Some("ada".into()), number: Some(4) };
        let bodies =
            |about: &About| replies("than", &github, &own, about).into_iter().map(|c| c.insert).collect::<Vec<_>>();
        assert_eq!(bodies(&about), ["Hi @ada, see a/b#4", "Thanks {author}"]);
        about.number = None;
        assert_eq!(bodies(&about)[0], "Hi @ada, see a/b#{number}");
        assert!(replies("bye", &github, &own, &about).is_empty());
    }
}
