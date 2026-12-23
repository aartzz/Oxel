//! Shared helpers for local git views: editor launching, default scan roots, error messages, and time formatting.

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use git::GitError;

pub const EDITOR_PRESETS: &[(&str, &str)] = &[
    ("Default app", ""),
    ("Zed", "zed {file}:{line}"),
    ("VS Code", "code -g {file}:{line}"),
    ("Cursor", "cursor -g {file}:{line}"),
    ("Sublime Text", "subl {file}:{line}"),
    ("Xcode", "xed -l {line} {file}"),
];

/// Default folders to scan when `[git] folders` is empty.
/// Never scans `~` directly, Desktop, Documents, or Downloads to avoid macOS permission prompts.
pub fn scan_roots(configured: &[String]) -> Vec<PathBuf> {
    let home = std::env::home_dir();
    if !configured.is_empty() {
        return configured
            .iter()
            .filter_map(|raw| {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    return None;
                }
                let path = expand_tilde(trimmed, home.as_deref());
                path.is_dir().then_some(path)
            })
            .collect();
    }
    let Some(home) = home else {
        return Vec::new();
    };
    const CANDIDATES: &[&str] =
        &["Code", "code", "Developer", "Projects", "projects", "src", "dev", "git", "repos", "work"];
    let mut seen = std::collections::HashSet::new();
    let mut roots = Vec::new();
    for name in CANDIDATES {
        let path = home.join(name);
        if path.is_dir() {
            // Avoid scanning the same folder twice on case-insensitive macOS APFS/HFS+.
            let key = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
            if seen.insert(key) {
                roots.push(path);
            }
        }
    }
    roots
}

pub fn expand_tilde(raw: &str, home: Option<&Path>) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/")
        && let Some(home) = home
    {
        return home.join(rest);
    }
    if raw == "~"
        && let Some(home) = home
    {
        return home.to_path_buf();
    }
    PathBuf::from(raw)
}

/// Splits a command string into argv tokens without invoking a shell.
/// Supports single quotes, double quotes, and backslash escapes outside single quotes.
pub fn split_command(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut single_quote = false;
    let mut double_quote = false;
    let mut chars = input.chars().peekable();

    while let Some(c) = chars.next() {
        if single_quote {
            if c == '\'' {
                single_quote = false;
            } else {
                current.push(c);
            }
        } else if double_quote {
            if c == '"' {
                double_quote = false;
            } else if c == '\\' {
                if let Some(&next) = chars.peek()
                    && matches!(next, '"' | '\\' | '$' | '`')
                {
                    current.push(next);
                    chars.next();
                } else {
                    current.push(c);
                }
            } else {
                current.push(c);
            }
        } else {
            match c {
                '\'' => {
                    single_quote = true;
                    in_token = true;
                }
                '"' => {
                    double_quote = true;
                    in_token = true;
                }
                '\\' => {
                    if let Some(next) = chars.next() {
                        current.push(next);
                        in_token = true;
                    }
                }
                c if c.is_whitespace() => {
                    if in_token {
                        tokens.push(std::mem::take(&mut current));
                        in_token = false;
                    }
                }
                _ => {
                    current.push(c);
                    in_token = true;
                }
            }
        }
    }
    if in_token {
        tokens.push(current);
    }
    tokens
}

/// Builds `(program, args)` from an editor template, substituting `{file}` and `{line}`.
/// When `line` is `None`, `:line` suffixes or `-l {line}` flags are omitted cleanly.
pub fn build_editor_command(template: &str, file: &Path, line: Option<usize>) -> Option<(String, Vec<String>)> {
    let parts = split_command(template.trim());
    let (program, rest) = parts.split_first()?;
    let file_str = file.to_string_lossy();
    let mut args = Vec::with_capacity(rest.len());
    let mut had_file = false;
    let mut skip_next = false;

    for (i, token) in rest.iter().enumerate() {
        if skip_next {
            skip_next = false;
            continue;
        }
        if line.is_none() && token == "-l" && rest.get(i + 1).is_some_and(|n| n == "{line}") {
            skip_next = true;
            continue;
        }
        let mut replaced = token.clone();
        if replaced.contains("{file}") {
            had_file = true;
            if line.is_none() {
                replaced = replaced.replace(":{line}", "");
            }
            replaced = replaced.replace("{file}", &file_str);
        }
        if replaced.contains("{line}") {
            match line {
                Some(n) => replaced = replaced.replace("{line}", &n.to_string()),
                None => {
                    replaced = replaced.replace("{line}", "");
                    if replaced.is_empty() {
                        continue;
                    }
                }
            }
        }
        args.push(replaced);
    }

    if !had_file {
        args.push(file_str.into_owned());
    }
    Some((program.clone(), args))
}

fn resolve_program(program: &str) -> PathBuf {
    let p = Path::new(program);
    if p.components().count() > 1 {
        return p.to_path_buf();
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(program);
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    for extra in ["/opt/homebrew/bin", "/usr/local/bin"] {
        let candidate = Path::new(extra).join(program);
        if candidate.is_file() {
            return candidate;
        }
    }
    p.to_path_buf()
}

/// Opens a file or folder in the configured editor, or the default macOS app when `editor` is empty.
pub fn open_in_editor(editor: &str, target: &Path, line: Option<usize>) -> Result<(), String> {
    if editor.trim().is_empty() {
        return Command::new("open")
            .arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Could not open {}: {e}", target.display()));
    }
    let Some((program, args)) = build_editor_command(editor, target, line) else {
        return Err("Editor command is empty.".into());
    };
    let resolved = resolve_program(&program);
    Command::new(&resolved)
        .args(&args)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not start editor \"{program}\": {e}"))
}

/// Reveals a file or folder in Finder on macOS.
pub fn show_in_finder(path: &Path) -> Result<(), String> {
    let mut cmd = Command::new("open");
    if path.is_file() {
        cmd.arg("-R");
    }
    cmd.arg(path).spawn().map(|_| ()).map_err(|e| format!("Could not open Finder: {e}"))
}

/// Plain-English error message and raw git details (when available) for the error bar.
pub fn describe_git_error(err: &GitError) -> (String, Option<String>) {
    match err {
        GitError::NoGit => ("Git is not installed or could not be found in PATH.".into(), None),
        GitError::NotFound(detail) => ("Repository or file could not be found.".into(), Some(detail.clone())),
        GitError::Conflict(detail) => (
            "Git stopped because of conflicts. Resolve the conflicted files, then continue or abort.".into(),
            Some(detail.clone()),
        ),
        GitError::Rejected(detail) => {
            ("Push was rejected because the remote has newer commits.".into(), Some(detail.clone()))
        }
        GitError::Auth(detail) => {
            ("Git authentication failed. Check your SSH keys or credentials.".into(), Some(detail.clone()))
        }
        GitError::HookFailed(detail) => ("A git hook stopped this operation.".into(), Some(detail.clone())),
        GitError::InvalidInput(detail) => (detail.clone(), None),
        GitError::UndoBlocked(detail) => (format!("Cannot undo: {detail}"), None),
        GitError::Command { what, stderr } => {
            (format!("Git {what} failed."), (!stderr.is_empty()).then(|| stderr.clone()))
        }
        GitError::Io(io) => (format!("File error: {io}"), None),
        GitError::Gix(detail) => ("Could not read repository data.".into(), Some(detail.clone())),
    }
}

/// Formats a Unix timestamp as relative time ("3 hours ago", "yesterday", "Jan 4, 2025").
pub fn ago_unix(unix: i64) -> String {
    if unix <= 0 {
        return String::new();
    }
    let now = ui::time::now();
    let gone = (now - unix).max(0);
    match gone {
        0..60 => "now".into(),
        60..3600 => {
            let m = gone / 60;
            if m == 1 { "1 minute ago".into() } else { format!("{m} minutes ago") }
        }
        3600..86_400 => {
            let h = gone / 3600;
            if h == 1 { "1 hour ago".into() } else { format!("{h} hours ago") }
        }
        86_400..172_800 => "yesterday".into(),
        172_800..2_592_000 => {
            let d = gone / 86_400;
            format!("{d} days ago")
        }
        _ => {
            let days = unix.div_euclid(86_400) + 719_468;
            let era = days.div_euclid(146_097);
            let doe = days - era * 146_097;
            let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let month = if mp < 10 { mp + 3 } else { mp - 9 } as usize;
            let day = doy - (153 * mp + 2) / 5 + 1;
            let year = yoe + era * 400 + i64::from(month <= 2);
            const MONTHS: [&str; 12] =
                ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
            format!("{} {day}, {year}", MONTHS[(month - 1).min(11)])
        }
    }
}

/// Shortens a path by replacing the home directory prefix with `~`.
pub fn display_path(path: &Path) -> String {
    if let Some(home) = std::env::home_dir()
        && let Ok(rest) = path.strip_prefix(&home)
    {
        return if rest.as_os_str().is_empty() { "~".into() } else { format!("~/{}", rest.display()) };
    }
    path.display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_commands_with_quotes_and_escapes() {
        assert_eq!(split_command("zed {file}:{line}"), vec!["zed", "{file}:{line}"]);
        assert_eq!(split_command("code -g \"{file}:{line}\""), vec!["code", "-g", "{file}:{line}"]);
        assert_eq!(
            split_command("'/Applications/Sublime Text.app/Contents/SharedSupport/bin/subl' {file}:{line}"),
            vec!["/Applications/Sublime Text.app/Contents/SharedSupport/bin/subl", "{file}:{line}"]
        );
        assert_eq!(split_command("my\\ editor  -l   {line} {file}"), vec!["my editor", "-l", "{line}", "{file}"]);
    }

    #[test]
    fn builds_editor_command_with_and_without_line() {
        let path = Path::new("/tmp/my repo/src/main.rs");
        assert_eq!(
            build_editor_command("zed {file}:{line}", path, Some(42)),
            Some(("zed".into(), vec!["/tmp/my repo/src/main.rs:42".into()]))
        );
        assert_eq!(
            build_editor_command("zed {file}:{line}", path, None),
            Some(("zed".into(), vec!["/tmp/my repo/src/main.rs".into()]))
        );
        assert_eq!(
            build_editor_command("xed -l {line} {file}", path, Some(7)),
            Some(("xed".into(), vec!["-l".into(), "7".into(), "/tmp/my repo/src/main.rs".into()]))
        );
        assert_eq!(
            build_editor_command("xed -l {line} {file}", path, None),
            Some(("xed".into(), vec!["/tmp/my repo/src/main.rs".into()]))
        );
        assert_eq!(
            build_editor_command("code", path, None),
            Some(("code".into(), vec!["/tmp/my repo/src/main.rs".into()]))
        );
    }
}
