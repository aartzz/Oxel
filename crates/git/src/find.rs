use crate::{
    Commit, GitError, Repo, Result, Stop,
    history::{collect_ref_labels, split_commit_message},
    run::{base_command, classify_error, map_spawn_error},
};
use std::{
    io::{BufRead, BufReader, Read},
    process::Stdio,
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::Duration,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InChanges {
    Count(String),
    Lines(String),
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct HistorySearch {
    pub words: String,
    pub person: String,
    pub since: String,
    pub until: String,
    pub path: String,
    pub changes: Option<InChanges>,
    pub all: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchEnd {
    Complete,
    Stopped,
    Limit,
}

impl HistorySearch {
    pub fn is_empty(&self) -> bool {
        self.words.trim().is_empty()
            && self.person.is_empty()
            && self.since.is_empty()
            && self.until.is_empty()
            && self.path.is_empty()
            && self.changes.is_none()
    }

    fn args(&self) -> Result<Vec<String>> {
        let mut args = Vec::new();
        for value in [&self.words, &self.person, &self.since, &self.until, &self.path] {
            check(value)?;
        }
        for word in self.words.split_whitespace() {
            args.push(format!("--grep={word}"));
        }
        if !self.person.is_empty() {
            args.push(format!("--author={}", self.person));
        }
        for (option, date, time) in [("since", &self.since, "00:00:00"), ("until", &self.until, "23:59:59")] {
            if date.is_empty() {
                continue;
            }
            if !valid_date(date) {
                return Err(GitError::InvalidInput("Use a real date in YYYY-MM-DD format.".into()));
            }
            args.push(format!("--{option}={date} {time}"));
        }
        if let Some(change) = &self.changes {
            let (flag, text) = match change {
                InChanges::Count(text) => ("-S", text),
                InChanges::Lines(text) => ("-G", text),
            };
            check(text)?;
            if text.is_empty() {
                return Err(GitError::InvalidInput("Enter text to find in changes.".into()));
            }
            args.push(format!("{flag}{text}"));
        }
        if self.all {
            args.extend(["--exclude=refs/oxel/*", "--exclude=refs/stash", "--all"].map(String::from));
        } else {
            args.push("HEAD".into());
        }
        args.push("--".into());
        let path = self.path.strip_prefix("./").unwrap_or(&self.path).trim_start_matches('/');
        if !path.is_empty() {
            args.push(path.into());
        }
        Ok(args)
    }
}

pub(crate) fn check(value: &str) -> Result<()> {
    if value.contains(['\0', '\r', '\n']) {
        return Err(GitError::InvalidInput("Search values cannot contain NUL or line breaks.".into()));
    }
    Ok(())
}

fn valid_date(date: &str) -> bool {
    let parts: Vec<_> = date.split('-').collect();
    let [year, month, day] = parts.as_slice() else { return false };
    if year.len() != 4
        || month.len() != 2
        || day.len() != 2
        || !parts.iter().all(|s| s.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    let year = year.parse::<u32>().unwrap_or_default();
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match *month {
        "02" => {
            if leap {
                29
            } else {
                28
            }
        }
        "04" | "06" | "09" | "11" => 30,
        "01" | "03" | "05" | "07" | "08" | "10" | "12" => 31,
        _ => return false,
    };
    year != 0 && day.parse::<u32>().is_ok_and(|d| (1..=days).contains(&d))
}

impl Repo {
    pub fn search_history(
        &self,
        what: &HistorySearch,
        most: usize,
        stop: &Stop,
        found: &mut dyn FnMut(Commit),
    ) -> Result<SearchEnd> {
        if stop.is_asked() {
            return Ok(SearchEnd::Stopped);
        }
        self.run_log(what.args()?, most, stop, found)
    }

    pub(crate) fn run_log(
        &self,
        args: Vec<String>,
        most: usize,
        stop: &Stop,
        found: &mut dyn FnMut(Commit),
    ) -> Result<SearchEnd> {
        let options = args.iter().take_while(|a| a.as_str() != "--").collect::<Vec<_>>();
        let all = options.iter().any(|a| a.as_str() == "--all");
        let regex = options.iter().any(|a| a.starts_with("-G"));
        if most == 0 {
            return Ok(SearchEnd::Limit);
        }
        let repo = self.open_gix()?;
        if !all && repo.head().map_err(|e| GitError::Gix(e.to_string()))?.is_unborn() {
            return Ok(SearchEnd::Complete);
        }
        let mut labels = collect_ref_labels(&repo);
        let mut cmd = base_command(self.path(), true);
        cmd.args([
            "--literal-pathspecs",
            "log",
            "-z",
            "--no-show-signature",
            "--no-ext-diff",
            "--no-textconv",
            "--regexp-ignore-case",
            "--all-match",
            "--fixed-strings",
            "--format=%H%n%P%n%an%n%ae%n%at%n%B",
        ])
        .args(args)
        .env("GIT_FLUSH", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
        let (mut child, group) = crate::process_group::Group::spawn(&mut cmd).map_err(map_spawn_error)?;
        let out = child.stdout.take().unwrap();
        let mut err = child.stderr.take().unwrap();
        let stderr = thread::spawn(move || {
            let mut bytes = Vec::new();
            err.read_to_end(&mut bytes).map(|_| String::from_utf8_lossy(&bytes).into_owned())
        });
        let (tx, rx) = mpsc::sync_channel(16);
        let reader = thread::spawn(move || {
            for record in BufReader::new(out).split(0) {
                let bytes = record?;
                let text = String::from_utf8_lossy(&bytes);
                let mut fields = text.splitn(6, '\n');
                let oid = fields.next().unwrap_or_default().to_owned();
                let parents = fields.next().unwrap_or_default().split_whitespace().map(String::from).collect();
                let author = fields.next().unwrap_or_default().to_owned();
                let email = fields.next().unwrap_or_default().to_owned();
                let time = fields.next().unwrap_or_default().parse().unwrap_or_default();
                let Some(message) = fields.next() else { continue };
                let (subject, body) = split_commit_message(message);
                let refs = oid.parse::<gix::ObjectId>().ok().and_then(|id| labels.remove(&id)).unwrap_or_default();
                if tx.send(Commit { oid, parents, author, email, time, subject, body, refs }).is_err() {
                    break;
                }
            }
            Ok::<_, std::io::Error>(())
        });
        struct LogGuard {
            child: Option<std::process::Child>,
            group: crate::process_group::Group,
            reader: Option<thread::JoinHandle<std::io::Result<()>>>,
            stderr: Option<thread::JoinHandle<std::io::Result<String>>>,
        }
        impl Drop for LogGuard {
            fn drop(&mut self) {
                if let Some(mut child) = self.child.take() {
                    self.group.kill();
                    let _ = child.kill();
                    let _ = child.wait();
                }
                if let Some(h) = self.reader.take() {
                    let _ = h.join();
                }
                if let Some(h) = self.stderr.take() {
                    let _ = h.join();
                }
            }
        }
        let mut guard = LogGuard { child: Some(child), group, reader: Some(reader), stderr: Some(stderr) };
        let mut count = 0;
        let end = loop {
            if stop.is_asked() {
                break SearchEnd::Stopped;
            }
            if count == most {
                break SearchEnd::Limit;
            }
            match rx.recv_timeout(Duration::from_millis(20)) {
                Ok(commit) => {
                    found(commit);
                    count += 1;
                }
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break SearchEnd::Complete,
            }
        };
        if end != SearchEnd::Complete {
            guard.group.kill();
        }
        drop(rx);
        let status = guard.child.take().expect("child present").wait()?;
        guard
            .reader
            .take()
            .expect("reader present")
            .join()
            .map_err(|_| std::io::Error::other("Git history reader stopped"))??;
        let said = guard
            .stderr
            .take()
            .expect("stderr present")
            .join()
            .map_err(|_| std::io::Error::other("Git diagnostics reader stopped"))??;
        if end == SearchEnd::Complete && !status.success() {
            if regex && said.contains("regex") {
                return Err(GitError::InvalidInput(said.trim().trim_start_matches("fatal: ").into()));
            }
            return Err(classify_error("log".into(), &said, ""));
        }
        Ok(end)
    }
}
