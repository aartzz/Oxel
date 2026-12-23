# 01 The gh login

**Status:** built on 23 December 2026, see the end · **Track:** A · **Size:** one session · **Needs:** nothing · **Used by:** 02, 04, 05, 09, 10, 23, 24, 28, 35, 38, 39

## Goal

Oxel can use the `gh` command the user is signed in to, for the things only GitHub's own app may do. First use:
pages of an organization that blocks Oxel open anyway.

## Today

- Nothing calls `gh`. `ApiError::AppBlocked` in `crates/github/src/http.rs` is recognized, and
  `crates/views/src/refused.rs` explains it with a link to the approval request.
- `Client::open` in `http.rs` sends every request, `Client::write` every change, `Client::graphql` every query.
- `Engine::sign_in` in `crates/sync/src/lib.rs` always asks for `SCOPES` from `crates/github/src/auth.rs`.

## What gh offers

- `gh auth status --json hosts` lists accounts, with `login`, `active`, `state`, `scopes` and `host`.
- `gh auth token --user LOGIN` prints a token. gh renews expiring tokens by itself, so never keep one: ask again
  for each command.
- `gh api -i PATH -H 'Accept: …'` prints status, headers, an empty line and the body. `--input -` reads a body from
  stdin, `-X` sets the method, `gh api graphql --input -` takes `{"query":…,"variables":…}`.
- Exit codes: 0 fine, 1 failed (also for a 304), 4 not signed in.
- gh refuses output with terminal escapes unless `--allow-escape-sequences` is there. Logs need that flag.

## Build

1. **A crate `crates/gh`** without UI and without the network. `Gh::find()` looks at the setting `gh.path`, then
   `/opt/homebrew/bin/gh`, `/usr/local/bin/gh`, `~/.local/bin/gh` and `PATH`. A Mac app started from the Dock has a
   short `PATH`, so don't rely on it. `accounts()`, `run(args, stdin, login) -> Output`, `lines(args, login)` for
   commands that keep printing, with a handle that ends the process when dropped.
2. **Which login:** without a switch. If the wanted login isn't gh's active one, get its token with
   `gh auth token --user` and pass it as `GH_TOKEN` to that one child process. Set `GH_PROMPT_DISABLED=1`,
   `NO_COLOR=1`, `GH_NO_UPDATE_NOTIFIER=1`.
3. **Match accounts by login**, never by "the active one": an Oxel account without a gh login of the same name has
   no gh features.
4. **Fallback for blocked organizations.** In `crates/sync/src/pages.rs`, when a want fails with `AppBlocked`, and the
   user allowed it for this owner, ask again through `gh api`, with the same key, `ETag` and page links. Remember the
   owner in the store setting `gh_owners:<account>`, so that the next want goes there directly. Changes in the outbox
   for such an owner go through `gh api -X … --input -`. Do it behind one trait next to `Client`, so nothing else
   in `sync` knows which way a request went.
5. **Ask first.** The page of a blocked organization offers "Use my gh login for walled". It says what that means:
   changes then come from GitHub's own app, and the organization's block doesn't apply to it. Off until clicked.
6. **Settings page,** section "GitHub CLI": found or not, its version, its accounts and scopes, the owners that use it
   with a button to stop, and the path. Settings `gh.enabled` (default on) and `gh.path`.
7. **Permissions on request.** `Engine::sign_in_for(&[&str])` signs in with `SCOPES` plus extra ones, and keeps the extras
   in the store setting `extra_scopes:<account>`, so that a later sign-in doesn't lose them. `delete_repo` isn't kept: it's asked for each time. The settings
   page lists the extras, and "Give up" signs in without them. `SignInAgain` takes the
   extra scopes and says what they allow in one sentence.

## Edge cases

- gh missing, not signed in, or older than the feature needs: the page says which, with the command to run. A gh login
  that lacks a scope shows `gh auth refresh -s SCOPE` to copy. Oxel never runs that itself.
- A command that hangs ends after 30 seconds, uploads after 10 minutes.
- `OXEL_READ_ONLY=1` blocks every `gh` command that changes something. Test it.
- Arguments are passed as a list, never through a shell. A title that starts with `-` can't become a flag:
  use `--title=…` or stdin.

## Tests

A small script `crates/gh/tests/fake_gh.sh` stands in for gh through `gh.path`. It answers `auth status`, `api -i` with an
ETag and a second page, and fails on request. The demo GitHub already blocks the organization `walled` in GraphQL. Give
it a repository, block it in REST too, and let the fake gh answer for it.

## Done when

- With the demo's blocked organization `walled`, a pull request opens after one click, a comment goes through, and restarting
  keeps the choice.
- No token appears in a log, an error message, or a command's arguments. `GH_TOKEN` is in the environment of that one child process,
  which other programs of the same user could read while it runs. That's why it's only used for a login that isn't gh's active one.
- Taking gh away (`gh.path` to a missing file) leaves the rest of the app as it was.

## Left out

Enterprise hosts (52). Signing in to Oxel with gh's token instead of its own.

## Built

In `crates/gh`, and `crates/sync/src/gh.rs` for who goes which way. Settings has "GitHub CLI" and "Extra permissions".

- **The way a request goes** is a `github::http::Way` below `Client`. Pages, the outbox and the cache don't know which one it was.
- **Read-only mode** decides by the command (`gh::changes`). A command it doesn't know counts as a change, so a feature
  that reads through a new command adds it there.
- **Tests** use `crates/gh/tests/fake_gh.sh`. With `OXEL_GITHUB` set it passes requests on to the fake GitHub, as the
  logins `mona-dev` and `sam-work`. On a fake GitHub the installed gh is only used when `gh.path` names it.
- **The installed gh** (2.106.0) was tried for reading only, in a test that is run by hand.
- **Decided on the way:** what a search finds in an organization goes through gh only when the search names it with
  `org:`, `user:` or `repo:`. Images and avatars never go through gh.
- **Never tried:** a real organization that blocks Oxel, and a sign-in that asks for an extra permission. The first needs
  such an organization, the second the user's approval on GitHub.
