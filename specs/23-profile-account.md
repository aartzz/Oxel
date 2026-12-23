# 23 Profile and account

**Status:** not started · **Track:** A · **Size:** one to two sessions · **Needs:** 01 (permissions on request), the scope `user` on request

## Goal

Edit your profile, status, lists and keys, and see what your account uses.

## Today

`crates/views/src/profile.rs` and `profile/` show a profile with the graph, repositories, stars, followers and people. "Edit profile" opens github.com.

## What GitHub answers

| What | Request | Scope |
|---|---|---|
| Name, bio, company, place, link, pronouns | `PATCH /user` | `user` |
| Status | Mutation `changeUserStatus(emoji, message, limitedAvailability, expiresAt, organizationId)` | `user` |
| Social accounts | `GET`, `POST`, `DELETE /user/social_accounts` | `user` |
| Email addresses | `GET`, `POST`, `DELETE /user/emails`, `PATCH /user/email/visibility` | `user` |
| Star lists | `user.lists`. Mutations `createUserList`, `updateUserList`, `deleteUserList`, `updateUserListsForItem(itemId, listIds)` | `user` |
| Keys | `GET`, `POST /user/keys`, `/user/gpg_keys`, `/user/ssh_signing_keys`, `DELETE` one | `admin:public_key`, `admin:gpg_key`, `admin:ssh_signing_key` |
| Blocked people | `GET /user/blocks`, `PUT`, `DELETE /user/blocks/{username}` | `user` |
| Usage | `GET /users/{username}/settings/billing/usage/summary`, `/usage`, `/premium_request/usage`, `/ai_credit/usage` | `user` |
| Following | `PUT`, `DELETE /user/following/{username}` | there already |
| Activity | `contributionsCollection`, `GET /users/{username}/events` | there already |
| README of a profile | the repository with the same name as the user | none |

## Build

1. **Edit profile** in place, as on github.com: the left column turns into fields with Save and Cancel.
2. **Status:** a dialog with emoji, words, "Busy", when to clear, and for which organization. On the picture in the header menu and on profiles.
3. **Star lists:** in the Stars tab as cards, and in a repository's star menu with ticks. New, rename, private, delete. This also answers "stars and lists" in Stage 5.
4. **Profile README** above the pinned repositories, with "Edit" that opens spec 09. Pinned ones can only be shown.
5. **Contribution activity** below the graph, month by month: commits by repository, pull requests, reviews, issues, "Show more activity". The year chooser. A click on a day filters it.
6. **Settings page "Account":** emails, keys, blocked people. For keys: "Add this Mac's key" lists `~/.ssh/*.pub`, shows the fingerprint, and sends only the public one.
   Deleting asks and names the last use.
7. **Settings page "Usage":** minutes, storage, Copilot and other usage of this month with small bars. Read only. Paying and budgets open github.com.
8. **Contributor details** by hovering: spec 45.
9. Sponsoring, achievements, packages (39) and pinned repositories: link or read only.

## Edge cases

- **None of this is asked for at sign-in.** A page explains the permission it needs and what it allows, then calls `sign_in_for`.
- Private profiles, suspended and deleted accounts (`ghost`), bots and Mannequins have no page: show what's known.
- Emails are private. Never put them in an address, a log or the demo.

## Done when

Tests for each row that changes something. The page without the scope was looked at. Nothing was changed on the real account.
