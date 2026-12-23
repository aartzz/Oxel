# 38 Actions extras

**Status:** not started · **Track:** B · **Size:** one session · **Needs:** 03, 01 only for attestations

## Goal

What the Actions pages still lack: the graph, caches, artifacts inside the app, writing workflows, and where a build came from.

## Today

Runs, jobs, logs, re-run, cancel, manual start, approvals and deleting artifacts work: `crates/views/src/actions/`. Links of steps and runs open the browser in places (`run.rs`).

## What GitHub answers

- Caches: `GET /repos/{owner}/{repo}/actions/caches`, `DELETE` by `key` or `/{cache_id}`, `/actions/cache/usage`. Waiting jobs: `/actions/concurrency_groups`, `/actions/runs/{run_id}/concurrency_groups`.
- Artifacts: `GET /repos/{owner}/{repo}/actions/artifacts/{artifact_id}/{archive_format}`, with `zip` as the format, redirects to a file. All logs: `/actions/runs/{run_id}/logs`.
- Delete a run, `POST /repos/{owner}/{repo}/check-suites/{check_suite_id}/rerequest`, `/check-runs/{check_run_id}/rerequest`, `/check-runs/{check_run_id}/annotations`.
- The summary of a job (`$GITHUB_STEP_SUMMARY`) isn't in the API. Check again: if it still isn't, link.
- Attestations: `GET /repos/{owner}/{repo}/attestations/{subject_digest}`, `gh attestation verify FILE -R REPO --format json`.
- The order of jobs isn't in the API: read `needs:` from the workflow file at the run's commit.
- Time and cost of a run: `/timing` is being closed. Take times from the jobs.

## Build

1. **Graph of a run:** jobs as boxes with lines, matrix jobs in one box, state and time, a click opens the job. The layout is a pure function with tests (`needs` → columns).
2. **Artifacts:** download with progress, look inside a zip without unpacking (spec 30), open one text file or picture in it. **Test results:** a JUnit XML in an artifact is shown as a list of failed tests, with "new", "also failed before".
3. **Failures first:** the first error of a failed job on top, with its lines, "Copy for an issue", and "Fix with Copilot" (04). Annotations as a list.
4. **Caches** page: size, last use, branch, how much of the limit is used, delete one or by filter. **Waiting:** what a queued job waits for.
5. **Workflow page:** its file with a link to edit (09), triggers in words, when it runs next, from the cron line in the user's own time. A badge to copy.
6. **Editing workflows:** in the editor of 09: completions for keys, `runs-on`, `uses:` with versions, and checks with the public JSON schema that Oxel brings along. Starter workflows from `actions/starter-workflows`.
7. **Compare two runs:** times by job and step, which changed. **Re-run with changes:** start a workflow again with the inputs of an earlier run.
8. **Alert me when this run ends,** from the page or for every run I started. The Dock icon shows progress.
9. Attestations of an artifact: which workflow, which commit, with "Verify".
10. Re-run single checks that aren't Actions. Delete runs, several at once.

## Edge cases

- `uses:` of a reusable workflow has jobs inside jobs, named `a / b`. The graph groups them.
- An artifact is deleted after its time: say when. Zips can be 5 GB: check the free space first.
- Names in a zip such as `../../x` are shown, never written outside the chosen folder.

## Done when

The demo has a run with 12 jobs, a matrix and a reusable workflow, and its graph matches github.com's for the same file. Tests for each change.
