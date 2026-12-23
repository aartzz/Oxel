# 19 Discussions

**Status:** not started · **Track:** A · **Size:** one to two sessions, reading first · **Needs:** nothing

## Goal

A repository's discussions, and an organization's, as on github.com, with everything the API allows.

## Today

"Discussions" is in the "More" menu of `crates/views/src/nav.rs`, and the inbox opens them in the browser (`crates/views/src/inbox.rs`). There's no type, want or demo answer.

## What GitHub answers

Only GraphQL.

- `repository.discussions(first, after, categoryId, states, answered, orderBy)`, `discussionCategories(first: 25)`, `pinnedDiscussions(first: 4)`, `hasDiscussionsEnabled`.
- `discussion(number:)`: `title bodyHTML body author category isAnswered answer poll upvoteCount viewerHasUpvoted locked closed stateReason labels reactionGroups viewerCan… viewerSubscription`,
  `comments(first: 50) { nodes { … replies(first: 50) } }`. Comments have `isAnswer`, `isMinimized`, `upvoteCount`.
- Searching: `search(type: DISCUSSION, query: "repo:… words")`, with `is:answered`, `category:`, `author:`, `label:`.
- Mutations: `createDiscussion(repositoryId, categoryId, title, body)`, `updateDiscussion(title, body, categoryId)`, `deleteDiscussion`, `closeDiscussion(reason)`, `reopenDiscussion`,
  `addDiscussionComment(discussionId, body, replyToId)`, `updateDiscussionComment`, `deleteDiscussionComment`, `markDiscussionCommentAsAnswer`, `unmarkDiscussionCommentAsAnswer`,
  `addDiscussionPollVote(pollOptionId)`, `addUpvote(subjectId)`, `removeUpvote`, `addReaction`, `removeReaction`, `lockLockable`, `unlockLockable`, `minimizeComment`, `addLabelsToLabelable`, `updateSubscription`.
- Forms: `.github/DISCUSSION_TEMPLATE/<category>.yml`, the same shape as issue forms.
- An organization's discussions live in one of its repositories. `/orgs/{org}/discussions` leads there.

## Build

1. Types `crates/github/src/discussions.rs`, wants and `Action::Discussion { repo, number, change }` in `crates/sync/src/discussions.rs`, queries in `discussions.graphql`, demo in
   `crates/testkit/src/demo/discussions.rs`: 12 discussions in 5 categories, with an answer, a poll, a locked one, a closed one, and one with 120 comments.
2. **`Route::Discussions { repo, category, query }`** at `/discussions`, `/discussions/categories/{slug}`, and **`Route::Discussion { repo, number }`** at `/discussions/{number}`. A repository tab "Discussions" when they're
   switched on, between Pull requests and Actions, with its count.
3. **The list:** pinned ones as cards at the top, categories in a sidebar 296 wide, search, sort (latest activity, newest, top), filters for label and answered. Rows: upvote button, emoji of the category, title,
   who and when, "Answered", number of comments.
4. **The page:** the shape of an issue, so take `crates/views/src/thread/draw.rs`'s comment box. The answer is shown below the question with "See full answer". Replies sit inside their comment, with their own
   field. Sort by oldest, newest, top. Sidebar: category, labels, participants, notifications, lock, delete.
5. **Polls:** bars with percentages after voting, choices before. One vote, can't be changed.
6. **New discussion:** choose a category, then the form or template.
7. The inbox and links in comments open the page. `#12` that is a discussion leads here.
8. Creating a poll or category, and pinning: no API, so the menu's entry opens github.com.

## Edge cases

- One category can only be started by maintainers ("Announcements"): GitHub refuses, so hide it for people without write access.
- Comments load in pages of 50 from both ends, like long issues.
- A deleted comment with replies stays as "This comment was deleted".
- Upvoting needs `viewerCanUpvote`.

## Done when

All mutations above have a test on the demo. A real discussion of `community/community` was read and compared with Chromium.
