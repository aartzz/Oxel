# 10 Codespaces

**Status:** not started · **Track:** B · **Size:** one session · **Needs:** 01, the scope `codespace` on request

## Goal

See, start, stop and create codespaces, and open one in an editor or a terminal.

## What GitHub answers

- `GET /user/codespaces`, `POST /user/codespaces/{codespace_name}/start` and `/stop`, `PATCH` (name, machine), `DELETE /user/codespaces/{codespace_name}`,
  `/exports`, `/publish`, `/machines`.
- Creating: `POST /repos/{owner}/{repo}/codespaces` or `POST /repos/{owner}/{repo}/pulls/{pull_number}/codespaces`, with `machine`, `devcontainer_path`, `location`,
  `idle_timeout_minutes`, `retention_period_minutes`. Choices from `/codespaces/machines`, `/codespaces/devcontainers`, `/codespaces/new`.
- `git_status` has ahead, behind, and whether something isn't pushed.
- A tunnel is needed for the rest, which gh has: `gh codespace ssh -c NAME`, `ports --json browseUrl,label,sourcePort,visibility`,
  `ports visibility`, `ports forward`, `logs --follow`, `code`, `cp`, `rebuild`. gh's login needs the scope too:
  `gh auth refresh -s codespace`, which the user runs.

## Build

1. `Route::Codespaces`, address `/codespaces`, in the side menu and in the "Code" menu of a repository and pull request.
2. The list by repository: name, branch, unsaved work, machine, state, last used. Refresh while one starts or stops.
3. Menu of one: open in VS Code, in the browser, in the terminal (runs `gh codespace ssh` in the user's terminal app), start, stop, rename,
   change machine, rebuild, export changes to a branch, delete.
4. "New codespace": branch, dev container, region, machine with its price group, and after how long it stops.
5. Ports of a running one: open, copy the address, change who sees it, forward to this Mac. Logs in the log view of Actions.
6. Secrets for codespaces: `GET /user/codespaces/secrets`, set and delete. See spec 37 for encrypting.

## Edge cases

- **A running codespace costs money.** The button to create one says how long it stays on, and deleting one with unsaved work asks, naming the
  work.
- Without the permission: the page explains it and asks for `codespace` through `sign_in_for`.
- Organizations can pay or forbid: `GET /repos/{owner}/{repo}/codespaces/new` says so.

## Done when

On the demo everything in steps 2 to 4 works, with states that change. The gh parts were tried with the fake gh. Nothing was created on
the real account.
