# 35 Repository settings: general and access

**Status:** not started · **Track:** B · **Size:** one session · **Needs:** 01 for deleting (`delete_repo` on request)

## Goal

The frame for a repository's settings, with its first pages: general and people. Specs 36 and 37 add theirs to it.

## What GitHub answers

- `PATCH /repos/{owner}/{repo}`: `name`, `description`, `homepage`, `visibility`, `default_branch`, `has_issues`, `has_wiki`, `has_projects`, `has_pull_requests`, `is_template`, `allow_merge_commit`, `allow_squash_merge`, `allow_rebase_merge`, `allow_auto_merge`, `allow_update_branch`,
  `delete_branch_on_merge`, the four texts for merge and squash messages, `web_commit_signoff_required`, `pull_request_creation_policy`, `archived`, `allow_forking`. Discussions: mutation `updateRepository(hasDiscussionsEnabled)`.
- `PUT /repos/{owner}/{repo}/topics`, `POST /repos/{owner}/{repo}/transfer` (`new_owner`, `new_name`, `team_ids`), `DELETE /repos/{owner}/{repo}` (needs `delete_repo`), `PUT`, `DELETE /repos/{owner}/{repo}/immutable-releases`.
- People: `GET /repos/{owner}/{repo}/collaborators`, `PUT`, `DELETE /repos/{owner}/{repo}/collaborators/{username}` (`permission`), `GET /repos/{owner}/{repo}/invitations`, `PATCH`, `DELETE` one, `GET /repos/{owner}/{repo}/teams`,
  `PUT`, `DELETE /orgs/{org}/teams/{team_slug}/repos/{owner}/{repo}`.
- Limits: `GET`, `PUT`, `DELETE /repos/{owner}/{repo}/interaction-limits`, `/interaction-limits/pulls/creation-cap`.
- Not in the API: the social picture (it can be read), LFS objects in archives, the sponsor button (that's `.github/FUNDING.yml`, so spec 09).

## Build

1. `Route::RepoSettings { repo, page }` at `/settings`, `/settings/access`, and one address per page as on github.com. The tab "Settings" only with `permissions.admin`. Pages at the left in GitHub's groups. A page is one module in `crates/views/src/repo_settings/`, and its
   entry one line in a table, so that 36 and 37 only add files.
2. **One kind of form for all of them,** `form.rs`: switch, field, choice, with "Saving…", "Saved" and GitHub's reason beside the field. Every change is `Action::RepoSetting { repo, change }`, sent by itself, without a save button, as github.com does it.
3. **General:** name (with what a new name breaks: Pages and actions used by others), template, default branch, features, pull requests with their messages, pushes, archive.
4. **Danger zone:** change visibility, transfer, archive, delete. Each explains what's lost, and needs the repository's full name typed in. **Oxel never does one of these from a list, a shortcut or the palette.** They don't go
   through the outbox either: only online, sent once, with the answer shown in the dialog. Deleting asks for `delete_repo` first through `sign_in_for`.
5. **Access:** people and teams with their role, search, invite, change, remove, invitations that wait. "Who can see this" in one line.
6. **Limits:** who may comment for how long, how many open pull requests per person.
7. After a rename or transfer: saved pages, tabs, favorites and the remotes of clones follow. Ask before changing a remote.

## Edge cases

- An organization's rule fixes a setting: GitHub refuses with a reason. Show the switch as locked afterwards.
- `maintain` may change some things: go by the refusal, not by a table of our own.

## Done when

Tests for each switch, on and off and refused. All dangerous ones run on the demo, and the dialog can't be confirmed by pressing Return twice.
