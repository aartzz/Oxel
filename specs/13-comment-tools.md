# 13 Comment tools

**Status:** not started · **Track:** A · **Size:** half a session · **Needs:** nothing, for blocking `user` or `admin:org` on request (01)

## Goal

The "…" menu of a comment has everything it has on github.com.

## Today

Comments can be changed, deleted, quoted, reacted to and linked. They are drawn in `crates/views/src/thread/draw.rs`.

## What GitHub answers

- `isMinimized`, `minimizedReason`, `viewerCanMinimize`. Mutations: `minimizeComment(subjectId, classifier)` with `SPAM`, `ABUSE`, `OFF_TOPIC`,
  `OUTDATED`, `DUPLICATE`, `RESOLVED`, `LOW_QUALITY`, and `unminimizeComment`. Look at REST's timeline first. If it lacks these, ask GraphQL by node id, as `my_reactions` does.
- Pinned comment on an issue: `PUT /repos/{owner}/{repo}/issues/comments/{comment_id}/pin`, `DELETE` the same.
- Earlier versions: `userContentEdits(first: 50) { nodes { id editedAt editor { login } diff deletedAt } }`. `diff` holds the text of that version.
- Who reacted: `reactions(content:, first: 20) { nodes { user { login } } }`.
- Blocking someone: `PUT /user/blocks/{username}` needs the scope `user`. For an organization: `PUT /orgs/{org}/blocks/{username}`, which needs `admin:org`.

## Build

1. **Hide** with its reason, and "Show comment" on a hidden one, which stays small: "This comment was marked as off-topic". Hidden comments
   load closed.
2. **Pin** and unpin, with the pinned comment shown above the timeline.
3. **"edited" is a menu:** each version with who and when. A click shows what changed, drawn by `render`'s word diff on the Markdown.
4. **New issue from a comment:** the text as a quote and a link back, in the new issue form.
5. **Copy as Markdown**, copy link, and quote only the selected words, with `r` as the key.
6. Pointing at a reaction lists who it's from.
7. "Report" opens github.com. Blocking asks, says what it does, and is offered only with the scope.
8. **Long threads:** between the first and last comments, "120 hidden items" with "Load more", as on github.com. Links to a comment load what's needed.
9. Fold a comment by its header, for the time the page is open.

## Edge cases

- A comment that is both hidden and the answer to a link: open it and mark it.
- Editing a comment someone changed in the meantime: show both texts, never overwrite silently. GitHub accepts whatever comes last, so compare
  `updated_at` right before sending.

## Done when

A test for each change on the demo, with a comment in every state. A thread with 1,000 comments opens within 50 ms from the cache.
