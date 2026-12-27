use crate::remote::Progress;
use crate::{GitError, Repo, Result};
use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

/// Refuses user-supplied names that start with `-` to prevent option injection.
pub(crate) fn validate_name(name: &str, label: &str) -> Result<()> {
    if name.is_empty() {
        return Err(GitError::InvalidInput(format!("{label} cannot be empty")));
    }
    if name.starts_with('-') {
        return Err(GitError::InvalidInput(format!("{label} cannot start with '-': {name}")));
    }
    if name.contains('\0') {
        return Err(GitError::InvalidInput(format!("{label} cannot contain NUL bytes")));
    }
    Ok(())
}

pub(crate) struct Output {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub status: std::process::ExitStatus,
}

impl Output {
    pub(crate) fn stdout_string(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    pub(crate) fn stderr_string(&self) -> String {
        String::from_utf8_lossy(&self.stderr).trim().to_owned()
    }
}

/// A program without a window. Windows would show a console for each, if only for a moment.
pub(crate) fn quiet(program: impl AsRef<OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // CREATE_NO_WINDOW
    command
}

pub(crate) fn base_command(cwd: &Path, read_only: bool) -> Command {
    let mut cmd = quiet("git");
    cmd.current_dir(cwd).env("GIT_TERMINAL_PROMPT", "0").env("GIT_EDITOR", "true").env("LC_ALL", "C");
    crate::signing::never_ask(&mut cmd);
    if read_only {
        cmd.env("GIT_OPTIONAL_LOCKS", "0");
    }
    cmd
}

impl Repo {
    pub(crate) fn git_read<I, S>(&self, args: I) -> Result<Output>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        run_git(self.path(), args, None, &[], true, true)
    }

    pub(crate) fn git_read_raw<I, S>(&self, args: I) -> Result<Output>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        run_git(self.path(), args, None, &[], true, false)
    }

    pub(crate) fn git_write<I, S>(&self, args: I) -> Result<Output>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        run_git(self.path(), args, None, &[], false, true)
    }

    /// Like `git_write`, but a refusal is no error.
    pub(crate) fn git_write_raw<I, S>(&self, args: I) -> Result<Output>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        run_git(self.path(), args, None, &[], false, false)
    }

    pub(crate) fn git_write_env<I, S>(&self, args: I, env: &[(&str, OsString)], stdin: Option<&[u8]>) -> Result<Output>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        run_git(self.path(), args, stdin, env, false, true)
    }

    pub(crate) fn git_write_progress<I, S>(&self, args: I, progress: &mut dyn FnMut(Progress)) -> Result<Output>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        run_git_progress(self.path(), args, progress)
    }
}

pub(crate) fn run_git<I, S>(
    cwd: &Path,
    args: I,
    stdin_data: Option<&[u8]>,
    extra_env: &[(&str, OsString)],
    read_only: bool,
    check_status: bool,
) -> Result<Output>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let arg_list: Vec<OsString> = args.into_iter().map(|s| s.as_ref().to_os_string()).collect();
    let what = describe_args(&arg_list);
    let mut cmd = base_command(cwd, read_only);
    cmd.args(&arg_list);
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    if stdin_data.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }

    let mut child = cmd.spawn().map_err(map_spawn_error)?;
    // Git may produce output before it finishes reading a patch. Drain both
    // output pipes while feeding stdin, and reap Git even after a broken pipe.
    let (out, written) = if let (Some(data), Some(mut stdin)) = (stdin_data, child.stdin.take()) {
        std::thread::scope(|scope| {
            let writer = scope.spawn(move || stdin.write_all(data));
            let out = child.wait_with_output();
            let written = writer.join().map_err(|_| std::io::Error::other("Git input worker stopped"))?;
            Ok::<_, std::io::Error>((out?, written))
        })?
    } else {
        (child.wait_with_output()?, Ok(()))
    };
    let output = Output { stdout: out.stdout, stderr: out.stderr, status: out.status };
    if check_status && !output.status.success() {
        return Err(classify_error(what, &output.stderr_string(), &output.stdout_string()));
    }
    written?;
    Ok(output)
}

pub(crate) fn run_git_progress<I, S>(cwd: &Path, args: I, progress: &mut dyn FnMut(Progress)) -> Result<Output>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let arg_list: Vec<OsString> = args.into_iter().map(|s| s.as_ref().to_os_string()).collect();
    let what = describe_args(&arg_list);
    let mut cmd = base_command(cwd, false);
    cmd.args(&arg_list).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());

    let mut child = cmd.spawn().map_err(map_spawn_error)?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let stdout_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = stdout_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });

    let mut stderr_all = Vec::new();
    if let Some(pipe) = stderr_pipe {
        let mut reader = BufReader::new(pipe);
        let mut line_buf = Vec::new();
        loop {
            line_buf.clear();
            let n = read_until_cr_or_lf(&mut reader, &mut line_buf)?;
            if n == 0 {
                break;
            }
            stderr_all.extend_from_slice(&line_buf);
            let text = String::from_utf8_lossy(&line_buf);
            if let Some(p) = parse_progress_line(&text) {
                progress(p);
            }
        }
    }

    let status = child.wait()?;
    let stdout = stdout_thread.join().unwrap_or_default();
    let output = Output { stdout, stderr: stderr_all, status };
    if !output.status.success() {
        return Err(classify_error(what, &output.stderr_string(), &output.stdout_string()));
    }
    Ok(output)
}

fn read_until_cr_or_lf<R: BufRead>(reader: &mut R, buf: &mut Vec<u8>) -> std::io::Result<usize> {
    let mut total = 0;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(total);
        }
        let pos = available.iter().position(|&b| b == b'\r' || b == b'\n');
        let take = match pos {
            Some(i) => i + 1,
            None => available.len(),
        };
        buf.extend_from_slice(&available[..take]);
        reader.consume(take);
        total += take;
        if pos.is_some() {
            return Ok(total);
        }
    }
}

pub(crate) fn parse_progress_line(line: &str) -> Option<Progress> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let trimmed = trimmed.strip_prefix("remote:").map(str::trim).unwrap_or(trimmed);
    let (phase_raw, rest) = trimmed.split_once(':')?;
    let phase = phase_raw.trim();
    if phase.is_empty() || phase.starts_with("fatal") || phase.starts_with("error") {
        return None;
    }
    let percent = rest
        .split('%')
        .next()
        .and_then(|before_pct| before_pct.split_whitespace().last())
        .and_then(|num| num.parse::<u8>().ok())
        .filter(|&p| p <= 100);
    if percent.is_some() || rest.contains("done") { Some(Progress { phase: phase.to_owned(), percent }) } else { None }
}

pub(crate) fn map_spawn_error(err: std::io::Error) -> GitError {
    if err.kind() == std::io::ErrorKind::NotFound { GitError::NoGit } else { GitError::Io(err) }
}

fn describe_args(args: &[OsString]) -> String {
    let mut args = args.iter().filter_map(|a| a.to_str());
    while let Some(arg) = args.next() {
        if arg == "-c" {
            args.next();
        } else if !arg.starts_with('-') {
            return arg.to_owned();
        }
    }
    "command".to_owned()
}

pub(crate) fn classify_error(what: String, stderr: &str, stdout: &str) -> GitError {
    let combined = if stderr.is_empty() { stdout } else { stderr };
    if let Some(why) = crate::signing::signing_problem(combined) {
        return GitError::Signing { why: why.into(), said: combined.to_owned() };
    }
    let lower = combined.to_lowercase();
    if lower.contains("authentication failed")
        || lower.contains("could not read username")
        || lower.contains("permission denied (publickey)")
        || lower.contains("invalid username or password")
    {
        return GitError::Auth(combined.to_owned());
    }
    if lower.contains("hook declined")
        || lower.contains("pre-commit hook")
        || lower.contains("commit-msg hook")
        || lower.contains("pre-push hook")
        || lower.contains("remote rejected")
    {
        return GitError::HookFailed(combined.to_owned());
    }
    if lower.contains("[rejected]")
        || lower.contains("non-fast-forward")
        || lower.contains("stale info")
        || lower.contains("fetch first")
    {
        return GitError::Rejected(combined.to_owned());
    }
    // Git's memory of conflicts writes to stderr, and the conflict itself stands in stdout.
    if lower.contains("conflict")
        || stdout.contains("CONFLICT (")
        || lower.contains("could not apply")
        || lower.contains("merge failed")
        || lower.contains("fix conflicts")
    {
        return GitError::Conflict(combined.to_owned());
    }
    GitError::Command { what, stderr: combined.to_owned() }
}

#[test]
fn git_can_write_output_while_still_reading_input() {
    let dir = tempfile::tempdir().unwrap();
    assert!(quiet("git").current_dir(dir.path()).arg("init").output().unwrap().status.success());
    let input = "unknown-path\n".repeat(32_768);
    let out = run_git(dir.path(), ["check-attr", "--stdin", "text"], Some(input.as_bytes()), &[], true, true).unwrap();
    assert_eq!(out.stdout_string().lines().count(), 32_768);
}
