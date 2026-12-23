# 22 Inbox

**Status:** not started · **Track:** A · **Size:** one session · **Needs:** 19 for opening discussions

## Goal

Everything that arrives in the inbox can be dealt with there, and rules can be made without the settings file.

## Today

`crates/views/src/inbox.rs`, `rules.rs`, `query.rs`, `crates/app/src/alerts.rs`. Discussions, invitations, security alerts and other kinds open github.com (`inbox.rs`, near line 190). Rules, filters and alerts are edited in the settings file.

## What GitHub answers

- Kinds (`subject.type`): `Issue`, `PullRequest`, `Discussion`, `Release`, `Commit`, `CheckSuite`, `RepositoryInvitation`, `RepositoryVulnerabilityAlert`, `RepositoryDependabotAlertsThread`, `WorkflowRun`,
  `TeamDiscussion`, `Gist`. A discussion's `subject.url` is empty: find it by title with `search(type: DISCUSSION)`.
- `PUT /notifications` and `PUT /repos/{owner}/{repo}/notifications` mark everything read up to `last_read_at`.
- Invitations: `GET /user/repository_invitations`, `PATCH` accepts, `DELETE /user/repository_invitations/{invitation_id}` declines. Organizations: `GET /user/memberships/orgs?state=pending`, `PATCH /user/memberships/orgs/{org}`.
- `PUT /notifications/threads/{thread_id}/subscription` with `ignored: true` mutes one thread for good.

## Build

1. **Open every kind natively:** releases (they have a page), commits (comments: spec 32), workflow runs and check suites (the run), discussions, gists, alerts (spec 34, until then the browser). `TeamDiscussion` opens the browser: the API has none any more.
2. **Invitations** as a card at the top, with Accept and Decline, who invites, and to what. Accepting asks once.
3. **Rules with buttons:** a page "Rules" with the list, its order by dragging, on and off, and a form: when (repository, organization, reason, author, label, kind, title words, check state) and then (archive, mark as read, snooze,
   highlight, alert, no alert, put in a group). **It shows the threads it would catch** in the last 60 days before saving. It writes the same settings file. "Make a rule from this" in a thread's menu.
4. **Mark everything as read** by repository, group, or all. It asks, and it can be undone only here, not at GitHub: say so.
5. **Groups:** by repository, by reason, by day, and custom ones by rule. **Focus:** a button that shows one thread after the other, full width, with Done, Snooze, Next as keys.
6. **Alert buttons:** Done, Snooze, Open on a Mac alert, through `UNUserNotificationCenter` actions. A reply field for comments and mentions. A summary at chosen times instead of single alerts. Quiet hours, and following macOS's Focus.
7. **Repositories you watch:** a page with every one, its level (all, participating, custom, ignore), changing several at once. `GET /user/subscriptions`, `PUT /repos/{owner}/{repo}/subscription`. Custom levels (only releases…) are only in
   GraphQL's `viewerSubscriptionCustom…` for reading, if at all: check, otherwise link.
8. **Why am I getting this?** The reason in words, with "Unsubscribe" and "Mute this thread".

## Edge cases

- "Saved" stays on this Mac. The page says it once.
- A bot that comments every minute: threads with more than 20 new comments by bots in a day are offered a rule.
- Snoozed threads that change: a setting says whether they come back early.

## Done when

Each kind in the demo's inbox opens in Oxel. Rules made with buttons and by hand in the file are the same afterwards, comments in the file included.
