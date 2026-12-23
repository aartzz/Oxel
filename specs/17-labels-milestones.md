# 17 Labels and milestones

**Status:** not started · **Track:** A · **Size:** half a session · **Needs:** nothing

## Goal

The buttons "Labels" and "Milestones" above a repository's lists open pages in Oxel.

## Today

Both open github.com from `crates/views/src/repo_list/draw.rs`. Label chips are `bits::label_chip`. The pickers can only choose.

## What GitHub answers

- `GET`, `POST /repos/{owner}/{repo}/labels`, `PATCH` (`new_name`, `color`, `description`), `DELETE /repos/{owner}/{repo}/labels/{name}`. The number of open issues
  comes from GraphQL: `labels(first: 100) { nodes { name color description issues(states: OPEN) { totalCount } pullRequests(states: OPEN) { totalCount } } }`.
- `GET`, `POST /repos/{owner}/{repo}/milestones` (`title`, `state`, `description`, `due_on`), `PATCH`, `DELETE /repos/{owner}/{repo}/milestones/{milestone_number}`. They have
  `open_issues` and `closed_issues`.

## Build

1. `Route::Labels { repo }` at `/labels`, `Route::Milestones { repo, closed }` at `/milestones`, `Route::Milestone { repo, number }` at `/milestone/{n}`. They sit under the tab Issues.
2. **Labels:** search, sort by name or number of issues, new, edit in place with a live chip, a color field with GitHub's palette and a dice, delete with
   the number of issues it's on. A click on a label opens the list with that filter.
3. **Milestones:** open and closed, sort by due date, how complete, or last change. A bar with the percentage, how late it is, open and closed counts. New, edit, close, delete.
4. **One milestone:** its text, the bar, and its issues in the list from `repo_list` with the search `milestone:"…"`. Drag to order: GitHub has no API for the order, so it isn't
   offered.
5. The label picker gets "Create label "words"" and "Edit labels". The milestone picker gets "Create milestone".
6. "Copy labels from another repository" compares both and says what it adds and changes before it does. `gh label clone` does the same, but not the preview.

## Changes

`Action::Label { repo, change }` and `Action::Milestone { repo, change }`. A renamed label changes every saved page that shows it: patch the saved lists of that repository,
and refresh the open one.

## Edge cases

- Label names with emoji, `/`, `?` or spaces: encode them in the path (`wants::encode`).
- Only people with write access see the buttons.

## Done when

Tests on the demo for every change. Both pages have GitHub's proportions in light and dark.
