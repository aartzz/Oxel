# 18 Lists of issues and pull requests

**Status:** not started · **Track:** A · **Size:** one session · **Needs:** nothing

## Goal

Change many at once, keep searches, and get the last filters of github.com.

## Today

`crates/views/src/repo_list/` for one repository, `crates/views/src/search.rs` across all. `terms.rs` changes the words of a search. The settings have `filters` and `searches`.

## Build

1. **Choose several:** a box on each row on pointing, `x` as the key, Shift-click for a range, a box above for all. The bar above then has: Close or Reopen (with reason),
   Label, Milestone, Assign, Type, Project, Mark as read, Subscribe. It sends one `Edit` per item through the outbox, which goes one per second: show
   "12 of 40" with Stop. Undo for ten seconds takes back what wasn't sent yet.
2. **"Active"** as github.com has it for pull requests, and the order **"Best match"**: leave `sort:` out of the search.
3. **`and`, `or` and brackets** in issue searches, with GraphQL's `type: ISSUE_ADVANCED`. `terms.rs` must leave words it doesn't know untouched. Add tests for nested brackets.
4. **Search by meaning:** a switch "Similar words", using `ISSUE_HYBRID`. If GitHub refuses, the switch goes away.
5. **Saved searches** in the sidebar: save, rename, order by dragging, icon and color, a count that refreshes in the background, an alert when something new appears. They are in the
   settings file already, so give them buttons.
6. **Group by** repository, milestone, assignee, label or review state. **Columns** to choose: labels, comments, assignees, checks, changed lines, last change.
7. **Export** the list as CSV or Markdown, up to the 1,000 results GitHub gives.
8. **Peek:** the space bar shows the thread on the right without opening it, arrows move on.
9. The menus "Reviews" and "Sort" with all of github.com's entries. Compare them signed out in Chromium.
10. **Prefetch** the first ten threads when the list has been still for a second, in the background budget.

## Edge cases

- GitHub's search shows at most 1,000 results: say so at the end of the list.
- An item changed in bulk that no longer fits the filter stays, greyed out, until the next refresh. Otherwise rows jump away under the pointer.
- Bulk changes on several repositories where the user may not write in all: say which ones are left out before sending.

## Done when

Closing 40 of the demo's issues works with a refusal in the middle: 39 are closed, and one is back with its message.
