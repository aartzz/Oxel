# 07 Projects in issues and pull requests

**Status:** not started · **Track:** A · **Size:** half a session · **Needs:** nothing, better after 06

## Goal

The sidebar of an issue or pull request shows its projects with their status, and the lists can be filtered by project.

## Today

`crates/views/src/thread/side.rs` draws the sidebar without "Projects". `crates/views/src/repo_list/filters.rs` has every filter
menu but that one. The picker is `crates/views/src/picker.rs`.

## What GitHub answers

- `projectItems(first: 20, includeArchived: false)` on `Issue` and `PullRequest`: each with `id`, `project { id title number url closed }`
  and `fieldValueByName(name: "Status")`. Other fields through `fieldValues`.
- The projects to choose from: `projectsV2` on the repository, and on its owner, both with `query:` for searching by name.
- Mutations: `addProjectV2ItemById`, `deleteProjectV2Item`, `updateProjectV2ItemFieldValue`, `clearProjectV2ItemFieldValue`.
- Searching: `project:OWNER/NUMBER` and `no:project`.
- **Without the scope the whole query fails.** Ask for this in a query of its own, so the thread still loads.

## Build

1. A want `thread_projects(repo, number)`, asked for after the thread, only when `has_scope("project")` is true.
2. Sidebar "Projects" as on github.com: title, then the status as a button with a picker. A caret opens the other fields: single
   select, iteration, number, text, date. Reuse the cell editors of `crates/views/src/project/cells.rs`.
3. The gear opens a picker with the repository's and the owner's projects, those in use ticked.
4. Changes are the existing `Action::Project` changes. They already patch the project's saved items. Let them patch
   `thread_projects` as well.
5. New issue and new pull request (`crates/views/src/create.rs`) get the same section. After GitHub made the issue, the outbox adds it:
   see how `Created` is used for that.
6. Lists: a "Projects" filter menu which writes `project:owner/number`, and "No project".

## Edge cases

- Without the scope: a line "Sign in again to see projects" in the sidebar, once, not a page-wide message.
- Closed projects are hidden in the picker, shown in the sidebar when the item is in one.
- A project the user can't write to: its status is text, not a button.

## Done when

On the demo: change the status from an issue, open the project, and the card is in the new lane, before and after GitHub's
answer. `DEMO_SCOPES="repo"` still shows the whole issue.
