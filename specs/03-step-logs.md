# 03 Logs while a job runs

**Status:** built 23 December 2026. Tried on the demo and, reading only, on a running job of `NixOS/nixpkgs`. A step opens by itself only if it finishes while Follow is on, at most three between two looks at the job. Opening a step or searching also turns Follow off. Not looked at: "Try again" after three refusals, and the menu while a job runs · **Track:** B · **Size:** half a session · **Needs:** nothing

## Goal

While a job runs, the log of every finished step can be read in Oxel. `PLAN.md` said logs only exist once the whole
job is done. That is no longer true.

## Today

`crates/views/src/actions/run.rs`, `log.rs` and `log_view.rs` show the log of a finished job through
`Want::Tail` on `GET /repos/{owner}/{repo}/actions/jobs/{job_id}/logs`. For a running job the page only says "GitHub hands out the log once the job is done" (`run.rs`).

## What GitHub answers

Tried on 23 December 2026 with running jobs of `rust-lang/rust`, `NixOS/nixpkgs`, `microsoft/vscode` and `pytorch/pytorch`:

- `GET /repos/{owner}/{repo}/actions/jobs/{job_id}/steps/{step_number}/logs` redirects to a text file, also while the job runs.
- **A finished step answers at once** or within a few seconds.
- **The step that is running answers 404** until it ends. So this is step by step, not line by line.
- The whole job's log redirects to a file that doesn't exist yet: 404 with `BlobNotFound`.
- Lines look as in the job's log: a time, a space, the text, with `##[group]` and colors. The first one starts with a
  byte order mark.
- Step numbers come from the job's `steps[].number`. They have gaps.

## Build

1. `wants.rs` in `crates/sync/src/actions.rs`: `step_log(repo, job, step)` as a `Want::Tail`, with the same limit as the job's log.
2. In the page of a running job, ask for a step's log when the step is finished and either opened or the last one that
   finished. Never ask for all of them: a job may have 40 steps, and each answer counts against the hourly limit.
3. A running step shows its name, a moving clock and "GitHub shows the output when this step is done". It opens by itself
   when it finishes, if the user is following the job.
4. **Follow:** a switch above the log, on from the start for a running job. It opens each step as it finishes and scrolls to
   the end. Scrolling up turns it off, as in a terminal.
5. A 404 on a step that has just finished: ask again after 3, then 10 seconds, then leave a "Try again".
6. When the job is done, the whole log replaces the pieces. The search in the log covers what's there so far and says so.
7. That sentence goes, and the page's menu gets "Open on github.com" for the output of the step that's running.

## Edge cases

- A re-run gives the job a new id. The pieces of the old one must not show.
- Skipped steps have no log. Say "Skipped" instead of asking.
- The refresh of a running job already exists. Hang this on it, don't add a second timer.

## Done when

- The demo GitHub has a run whose steps finish every few seconds, and the page fills up by itself with Follow on.
- Read with the user's account, reading only: a running job in a large public repository shows its finished steps.
- `STAGE0.md` and `PLAN.md` no longer say that running logs are impossible.
