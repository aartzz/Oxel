# 32 Activity and commits

**Status:** not started · **Track:** B · **Size:** half a session · **Needs:** nothing

## Goal

Comments on commits, the activity page of a repository, and deployments.

## What GitHub answers

- Commit comments: `GET`, `POST /repos/{owner}/{repo}/commits/{commit_sha}/comments` (`body`, `path`, `position`), `PATCH`, `DELETE /repos/{owner}/{repo}/comments/{comment_id}`, reactions on them.
- `GET /repos/{owner}/{repo}/commits/{commit_sha}/pulls`, `/branches-where-head`. Statuses and checks are used already.
- Activity: `GET /repos/{owner}/{repo}/activity` with `ref`, `actor`, `time_period`, `activity_type` (push, force push, branch creation, deletion, merges). Pages go by `before` and `after`.
- Deployments: `GET /repos/{owner}/{repo}/deployments`, `/deployments/{deployment_id}/statuses`, `GET /repos/{owner}/{repo}/environments`. GraphQL `deployments { latestStatus { state environmentUrl logUrl } }`.
- `POST /repos/{owner}/{repo}/statuses/{sha}` and creating deployments: for machines. Left out.

## Build

1. **Commit page** (`crates/views/src/code/commit.rs`): comments on the commit and on lines, with the field from threads. Its pull request, the tags that contain it, "Revert" and "Cherry-pick" in a clone, the parents, "Browse files", signature details.
2. **`Route::Activity { repo, … }`** at `/activity`: who pushed what when, force pushes with "Compare" of before and after, filters for branch, person, kind and time.
   **This finds lost work:** a force push shows the old commit, with "Restore as a branch" (`POST /repos/{owner}/{repo}/git/refs`).
3. **`Route::Deployments { repo, environment }`** at `/deployments`: environments with their latest state and address, the history, a link to the run. On the repository page in the sidebar, and on a pull request "This branch was deployed", with "View deployment".
4. The inbox opens commit comments here.

## Edge cases

- `position` is a place in the diff, not a line. Take it from the rows of `render`.
- A commit that no branch contains gets the note github.com shows.
- Activity needs push access in some repositories: then the page says so.

## Done when

Tests for commenting on a commit and restoring a branch on the demo. The three pages were compared with github.com.
