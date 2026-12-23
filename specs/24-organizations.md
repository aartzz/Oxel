# 24 Organizations

**Status:** not started · **Track:** A · **Size:** two sessions, reading first · **Needs:** 01, `read:org` is there, the rest on request

## Goal

An organization's pages: overview, people, teams, and the settings the API allows.

## Today

`Route::Profile` shows an organization with overview, repositories, projects and people. `/orgs/{org}/…` opens the browser.

## What GitHub answers

- `GET /orgs/{org}`, `/orgs/{org}/members` (`role`, `filter=2fa_disabled` for owners), `/outside_collaborators`, `/invitations`, `/failed_invitations`, `PUT`, `DELETE /orgs/{org}/memberships/{username}`, `/public_members/{username}`.
- Teams: `GET`, `POST /orgs/{org}/teams`, `GET`, `PATCH`, `DELETE /orgs/{org}/teams/{team_slug}`, `/members` (with `role` and `inherited`), `/memberships/{username}`, `/repos`, `/repos/{owner}/{repo}`, `/teams` for those inside.
  Mine: `GET /user/teams`.
- `PATCH /orgs/{org}`: name, text, rights of members, default settings of new repositories.
- Issue types and fields: `/orgs/{org}/issue-types`, `/orgs/{org}/issue-fields`, `POST`, `PUT` or `PATCH`, `DELETE`.
- Webhooks `/orgs/{org}/hooks`, rulesets `/orgs/{org}/rulesets`, secrets and variables `/orgs/{org}/actions/secrets`, `/actions/variables`, roles `/orgs/{org}/organization-roles`, custom properties `/orgs/{org}/properties/schema`.
- Security for all repositories: `/orgs/{org}/dependabot/alerts`, `/code-scanning/alerts`, `/secret-scanning/alerts`.
- Apps: `/orgs/{org}/installations`. Token requests: `/orgs/{org}/personal-access-token-requests`. Blocked people: `/orgs/{org}/blocks`. API use: `/orgs/{org}/insights/api/summary-stats`. Usage: `/organizations/{org}/settings/billing/usage`.
- The audit log's API needs Enterprise Cloud: link.

## Build

**First session, reading and teams**

1. Addresses `/orgs/{org}/people`, `/teams`, `/teams/{slug}`, `/repositories`, `/projects`, `/discussions`. `ProfileTab` gets `Teams`. A page for one team: members, repositories, teams inside, who is a maintainer.
2. **People:** role, public or not, two-factor for owners, search, filters. Invite by login or email, change the role, remove. Invitations that wait.
3. **Teams:** new, edit, add and remove people and repositories with their level, review assignment is only on github.com. Mentioning a team leads to its page.
4. "Leave organization" and "Make my membership public" on your own row.

**Second session, settings for owners**

5. `Route::OrgSettings { org, page }` at `/organizations/{org}/settings/…`, with the shape of spec 35. General, member rights, repository defaults, issue types, issue fields, roles, webhooks, rulesets, secrets and variables, custom
   properties, blocked people, apps (read only), token requests with Approve and Deny, usage. Take every part from specs 35 to 37: the requests have the same shape.
6. **Security overview:** alerts of all repositories in one list, by kind, severity and repository. Pages from spec 34. Campaigns (`/orgs/{org}/campaigns`) with
   their progress, and which security configuration (`/orgs/{org}/code-security/configurations`) holds for which repository.

## Edge cases

- `read:org` lets a member see teams they may see. A 403 or 404 means "not visible to you", not "doesn't exist".
- Owners only: hide the settings when `viewerCanAdminister` is false.
- Removing someone deletes their forks of private repositories. Say it in the question.
- Organizations with SAML: `refused.rs` explains it already.

## Done when

The demo has the organization `acme` with 8 people, 3 teams (one inside another), an invitation, and an owner and a member to sign in as. Both see the right buttons.
