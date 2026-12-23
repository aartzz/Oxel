# 12 Issue relations and fields

**Status:** not started · **Track:** A · **Size:** one session · **Needs:** nothing

## Goal

An issue's sidebar and menus have everything github.com has: what blocks it, duplicates, a branch for it, fields, and moving it elsewhere.

## Today

`crates/views/src/thread/side.rs` has assignees, labels, type, milestone, sub-issues, lock, pin and subscribe. Closing takes a reason.
**Known gap:** an issue says "You're not receiving notifications" because its query doesn't ask for `viewerSubscription`.

## What GitHub answers

| What | Read | Change |
|---|---|---|
| Blocked by, blocking | `blockedBy`, `blocking`, `issueDependenciesSummary` | `addBlockedBy(issueId, blockingIssueId)`, `removeBlockedBy` |
| Related | `relatesTo` | `addRelatesTo`, `removeRelatesTo` |
| Duplicate | `duplicateOf`, `stateReason` | `closeIssue(stateReason: DUPLICATE, duplicateIssueId)`, `unmarkIssueAsDuplicate` |
| Branches | `linkedBranches` | `createLinkedBranch(issueId, oid, name, repositoryId)`, `deleteLinkedBranch(linkedBranchId)` |
| Fields | `issueFieldValues`, on the owner `issueFields` | `setIssueFieldValue(issueId, issueFields)` |
| Status (preview) | `status`, `GET /repos/{owner}/{repo}/planning-statuses` | `setIssueStatus(issueId, statusId)` |
| Order of sub-issues | `subIssues` | `reprioritizeSubIssue(issueId, subIssueId, afterId)` |
| Pull requests that close it | `closedByPullRequestsReferences` | `addCloseIssueReferences`, `removeCloseIssueReferences` |
| Move, delete | `viewerCanDelete`, repositories of the same owner | `transferIssue(issueId, repositoryId, createLabelsIfMissing)`, `deleteIssue(issueId)` |
| Suggestions by agents (preview) | `GET /repos/{owner}/{repo}/issues/{issue_number}/suggestions` | `applyPendingIssueSuggestions`, `rejectPendingIssueSuggestions` |
| Documents (preview) | `GET /repos/{owner}/{repo}/issues/{issue_number}/artifacts` | `POST` to the same |

## Build

1. A query `issue_extra` beside `pull_extra` in `crates/sync/src/wants.rs`, with all of the above and `viewerSubscription`. The previews go in a
   second query, so that a change by GitHub breaks only them.
2. Sidebar "Relationships": parent, blocked by, blocking, related, duplicate of. The gear offers each, and opens the issue picker, which
   finds by number, link and words. A blocked issue has the red mark beside its title and in lists.
3. Sidebar "Development": linked branches and pull requests. "Create a branch": name (GitHub's own pattern `12-title-of-issue`), repository, from which
   branch, and then: nothing, check out in the clone, or check out in a new worktree. The last two use `crates/git`.
4. Issue fields under the type, with pickers by kind. Status the same way if the repository has planning statuses.
5. Closing as a duplicate asks which one, and the timeline says so.
6. Drag sub-issues to order them. Turn a task list item into a sub-issue from its menu.
7. The menu "…" of an issue: Transfer (with a repository picker), Delete (only when allowed, and it asks for the number), Convert to discussion opens
   github.com since there's no API for it.
8. Suggestions: a box above the comment field with each change, Accept and Dismiss. Documents: a list in the sidebar. Markdown opens in Oxel, HTML in
   the browser.

## Edge cases

- A relation to an issue in a repository the user can't see: GitHub gives nothing. Show "1 issue you can't see".
- A circle of blockers: GitHub refuses. Show its words.
- After a transfer the old address leads to the new one. Follow it, in the tab and in the inbox.

## Done when

Every row of the table has a test for the change and for taking it back. The gap in `NEXT.md` about notifications is gone.
