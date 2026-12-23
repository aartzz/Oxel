# 16 Stacks and merging

**Status:** not started · **Track:** A · **Size:** one session · **Needs:** nothing

## Goal

Stacked pull requests are shown, made and merged as on github.com, and the merge box has the last missing buttons.

## Today

`crates/views/src/thread/merge.rs` merges, sets auto-merge, uses the queue, updates the branch, deletes and restores it. Lists show a stack's
mark: see `stack` in `crates/sync/src/lists.rs`.

## What GitHub answers

- `pullRequest.stack { id number size baseRefName entries { nodes { position pullRequest { … } } } }`.
- `GET`, `POST /repos/{owner}/{repo}/stacks` (`pull_requests`, from bottom to top, each based on the one before),
  `POST /repos/{owner}/{repo}/stacks/{stack_number}/add`, `POST /repos/{owner}/{repo}/stacks/{stack_number}/unstack`.
- **A stack is only merged with** `PUT /repos/{owner}/{repo}/pulls/{pull_number}/merge-async`: `merge_method`, `merge_action`, `sha`, `commit_title`, `commit_message`. It answers with a `uuid`.
  `GET /repos/{owner}/{repo}/pulls/{pull_number}/merge-async/{uuid}` says pending, merged or why not. It merges everything below too.
- Mutations: `revertPullRequest(pullRequestId, title, body, draft)`, `updatePullRequestBranch(updateMethod: REBASE)`.
- `viewerMergeHeadlineText(mergeType:)`, `viewerMergeBodyText(mergeType:)`: the message GitHub would use.
- `mergeQueue(branch:) { entries { nodes { position state estimatedTimeToMerge pullRequest { … } } } }`.
- Rules in force: `GET /repos/{owner}/{repo}/rules/branches/{branch}`.

## Build

1. **Stack box** above the conversation: every pull request with its state, the current one marked, links between them, "Add to stack", "Unstack".
2. **Make a stack** from local branches: on the git client's branches page, choose branches that follow each other, push them, and create the pull requests with
   the right bases. The new pull request form offers "On top of #12".
3. **Merge a stack:** the button says how many it merges. The state comes from the `uuid`, every 2 seconds for a minute, then every 15.
   After a push below, "Rebase the stack" does it locally with `git rebase --update-refs` and pushes with a lease.
4. Use `merge-async` for ordinary merges too when GitHub times out on the usual one.
5. **Revert** on a merged pull request: opens the new one when it's there.
6. **The message** in the merge box is GitHub's, by method, and can be edited. The method last used here is remembered by repository.
7. **Merge queue page:** `Route::MergeQueue { repo, branch }`, address `/{owner}/{repo}/queue/{branch}`, with position, state and time left. Leave the queue, jump to the front.
8. **Why it can't merge,** in one list: missing reviews, code owners, checks with a link each, conflicts, unresolved conversations, signed commits, a rule by name.
9. **Conflicts:** "Resolve in Oxel" checks the branch out in a worktree, merges the base, opens the resolver of `crates/views/src/local/conflicts.rs`, commits and
   pushes. Without a clone, it offers to make one.
10. "Rebase" beside "Update branch". The note that a fork's branch can be changed by maintainers (`maintainerCanModify`), with its switch. "Archive" (`archivePullRequest`) in the menu.

## Edge cases

- Merging isn't `repeatable`. After an uncertain answer, look at the state first.
- A merge that waits: closing the tab doesn't lose it. The outbox keeps the `uuid`.

## Done when

On the demo: a stack of three is made, one is changed in the middle, rebased and merged. Revert, queue and conflict each have a test.
