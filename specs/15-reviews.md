# 15 Reviews

**Status:** not started · **Track:** A · **Size:** one session · **Needs:** better after 14

## Goal

A review started in Oxel can be finished on github.com and the other way round, and everything around reviewers works.

## Today

Line comments wait in a draft that only Oxel knows, and go out as one review with `Edit::Review`. `Edit::Reviewers` and `Edit::Resolve` exist.

## What GitHub answers

- **The pending review:** `reviews(states: PENDING, first: 1)` on the pull request, which only shows the user's own.
- Mutations: `addPullRequestReview` without `event` starts one, `addPullRequestReviewThread` adds a comment (`path`, `line`, `side`, `startLine`, `startSide`,
  `subjectType`, `body`), `addPullRequestReviewThreadReply`, `updatePullRequestReviewComment`, `deletePullRequestReviewComment`, `submitPullRequestReview` (`event`, `body`),
  `deletePullRequestReview`.
- `dismissPullRequestReview(pullRequestReviewId, message)`, `updatePullRequestReview`, `requestReviews(union: true)`, `rerequestReviews`.
- `suggestedReviewers`, `reviewDecision`, `latestOpinionatedReviews`, `reviewRequests` with `asCodeOwner`.

## Build

1. **One pending review, shared with github.com.** "Start a review" makes it there. Each further comment is added right away through the outbox. Offline, comments
   wait and are added in order. Once spec 44 is built, its setting `offline.send` decides whether they wait for a click. A setting `reviews.keep_drafts_local` keeps today's way for people who don't want half a review on GitHub.
2. When the page opens and GitHub has a pending review that Oxel doesn't know, its comments show as pending, with "Finish your review".
3. Edit and delete pending comments. "Cancel review" asks, with the number of comments.
4. "Review changes" with Comment, Approve, Request changes, as today. Approving your own isn't offered. A summary is needed for Request changes.
5. **Reviewers in the sidebar:** the state of each, a circle arrow to ask again, "Dismiss" with a reason, suggested ones first in the picker, teams, code owners
   with their shield. Ask Copilot: spec 04.
6. **Conversations:** a menu with all open ones, which jumps to each. "Resolve" also from the conversation tab. Outdated ones show the old lines.
   Hide or show resolved ones.
7. **Suggestions in one commit:** "Add to batch" on several, and commit them together with `createCommitOnBranch`. `Suggest` makes one today.
8. **Review queue:** from the home page or the palette, "Next review" goes to the next pull request that waits for the user, with how many are left.
9. Change the text of a sent review.

## Edge cases

- The user submits on github.com while Oxel has comments waiting: they start a new pending review, and the page says so.
- A comment on a line that no longer exists after a push: GitHub refuses. Keep the text, offer to comment on the file.
- The two requests of a review must not swap: the outbox sends in order. Add a test with a refused first one.

## Done when

Tests on the demo for: start here and finish there, start there and finish here, offline, a push in between, and dismissing.
