# 27 New repository and forks

**Status:** built 23 December 2026, tried on the demo with a taken name, a refusal, a fork that needs 5 seconds, a template, a sync that conflicts, and with bare repositories on this Mac. Never tried: real creating, forking and pushing (needs the user's account). Defaults: new repositories start private; going public asks only when files or history go along (import, publish); a template has "Use this template" next to Code, not in place of it; the import copies branches and tags, not `refs/pull`, and can't be stopped; publishing pushes the branch in front only · **Track:** B · **Size:** one session · **Needs:** nothing

## Goal

Create a repository, fork one, keep the fork up to date, start from a template, and put a local folder on GitHub.

## Today

"New repository" (`crates/views/src/home.rs`, `crates/app/src/workspace/header.rs`) and "Fork" (`crates/views/src/code/title.rs`) open github.com. The clone form exists in `crates/views/src/local/clones.rs`.

## What GitHub answers

- `POST /user/repos`, `POST /orgs/{org}/repos`: `name`, `description`, `private` or `visibility`, `auto_init`, `gitignore_template`, `license_template`, `homepage`, `has_…`, `is_template`.
- Templates of files: `GET /gitignore/templates`, `GET /licenses`. Is the name free: `GET /repos/{owner}/{repo}` answers 404.
- From a template: `POST /repos/{template_owner}/{template_repo}/generate` (`owner`, `name`, `description`, `include_all_branches`, `private`).
- Fork: `POST /repos/{owner}/{repo}/forks` (`organization`, `name`, `default_branch_only`). It works in the background for up to minutes: ask for the new repository until it's there. Forks: `GET /repos/{owner}/{repo}/forks`.
- Up to date: `POST /repos/{owner}/{repo}/merge-upstream` (`branch`). 409 means conflicts. How far behind: `GET /repos/{owner}/{repo}/compare/{basehead}` with `upstream:branch`.
- Importing from another git server: the old import API is closed, so clone and push do it here.

## Build

1. `Route::NewRepo { template }` at `/new`. Owner with picture, name with a live check, description, public or private, README, .gitignore and license with search. Notes as on github.com. `/new/import` as a second tab: any git address, cloned as a mirror
   into `OXEL_HOME/scratch` (readable only by the user, emptied at launch) and pushed. Only `https`, `ssh` and `git` addresses.
2. After creating: the repository's page. If it's empty, the page has the quick setup with the commands, and "Clone" or "Push an existing folder".
3. **Publish a folder:** on the page of a local clone without a remote, or for a folder without git: `git init`, first commit (shows what goes in, warns about files over 50 MB and names such as `.env`), create, add `origin`, push.
4. **Fork** as a dialog: owner, name, only the default branch. Then a waiting page that opens the fork. If there's a fork already, the button leads there. The number next to it opens `Route::Forks` at `/forks`, which this spec owns. Specs 29 and 33 link to it.
5. **A fork's page:** "3 commits ahead, 12 behind", with "Sync fork" and "Contribute". With conflicts, it offers to merge in a clone.
6. **Use this template** in place of Code on a template.
7. Give the new repository the user's usual choices: the last ones are remembered.
8. Entries in the create menu, on the home page, and in the palette.

## Changes

`Action::CreateRepo`, `Action::Fork`, `Action::SyncFork`. The first two aren't `repeatable`: after an uncertain answer, look whether it's there. `my_repos` shows it at once.

## Edge cases

- Organizations may forbid creating or public repositories. Show GitHub's reason at the field.
- Names: GitHub turns other characters into `-`. Show the result while typing.
- **Making something public asks** and says that anyone can see all of its history.

## Done when

Every way to create one works on the demo, with a taken name, a refusal, and a fork that needs 5 seconds. Publishing a folder was tried with a local bare repository.
