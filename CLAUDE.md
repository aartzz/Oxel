# Oxel

A native Mac app that replaces the browser tab for GitHub: GitHub's look, a local
cache, and a full git client. Rust and GPUI, no webview, open source. The user builds it
full-time with Claude.

## Read first

1. `NEXT.md`: what to build now. Each feature has its spec in `specs/`, with the rules in `specs/README.md`.
2. `PLAN.md`: decisions, architecture, performance targets, stages.
3. `STAGE0.md`: what the prototypes measured, and what is still open.
4. `docs/gpui-notes.md`: GPUI lessons that cost time to learn. Read it before writing UI.

## Where things stand (23 December 2026)

- Stage 0 is done. Verdict: keep GPUI.
- **Stages 1 to 3 are built, and Actions, customization and projects from Stage 4.** `NEXT.md` says what
  is left and what was never tried. App code is in `crates/`.
- The repository is private: `froziiik/Oxel` on GitHub. Pushing there is allowed.
- **Never credit Claude in commits or pull requests.** No `Co-Authored-By`, no other line.
  The user has complained about it.
- Work so far happened in the worktree `.claude/worktrees/actions`, on the branch `actions`.
  `main` has all of it. The other branches are finished and can be ignored.

## Decided by the user, don't reopen

- Pure GPUI. No Tauri, no webview, no plugin system.
- The look follows GitHub closely by default. No GitHub logo or Octocat as branding. The
  accent color, the theme and the first tab are the user's choice, so take colors from
  `cx.palette()` and never assume that the first tab is the inbox.
- Full git client is in scope. macOS first.
- Several github.com accounts from the start. Enterprise Server later.
- Extras: command palette and keys, smart inbox rules, offline cache. Not named
  workspaces or split panes.
- Name: Oxel. The icon is `assets/Oxel.icns`. Inside the app only the emblem shows, without
  its background: `ui::emblem`.
- Moving around works as on github.com: a click stays in the tab, Cmd-click opens a new one.
  Tabs share one surface with the header and stay level with the window's buttons.

Weekly pains to solve: slow pages, tab chaos, noisy notifications, context switching.

License: GPL-3.0-or-later, confirmed 23 December 2026. No server, no telemetry. Code from
Zed's GPL crates may be reused with credit.

## Login facts

- Oxel is an **OAuth App**, not a GitHub App. GitHub Apps can't read notifications
  according to the docs, and need installing per account or organization.
- Client ID `Ov23liHAlVrrrbfTHUoZ`. It is public. There is no client secret and none is
  needed.
- Device flow works. Scopes: `repo notifications read:org read:user project gist user:follow workflow`.
  Without `read:user` GitHub only counts a person's contributions to private repositories and
  doesn't name them. The user agreed to the last three on 23 December 2026, for one new sign-in
  instead of several. Add `workflow` and `read:packages` only when a feature needs them.
- A new scope reaches an account only when the user signs in again. `Engine::has_scope`
  says whether it's there, and `SignInAgain` opens the sign-in.
- Tokens last 8 hours. Renewing needs no secret but **ends the old token at once**, so
  one place renews, and saves the new token to the Keychain before anything uses it.
- macOS lets only the program that made a Keychain item delete it (error -25244), unless the
  older call is used. `vault.rs` does that, and signing in again makes the item anew.
- `spikes/login_check.py` is a working example of the flow. Never print tokens.
- Not seen yet: what an organization that blocks Oxel answers, for reading or
  commenting. Planned fallback: the user's `gh` login.

## This machine

- M2 Pro, 16 GB RAM, 120 Hz display. Disk space is tight, about 13 GB free.
  Each worktree builds into its own `target`, and the one in `actions` has reached 20 GB. A
  second full build may not fit, so ask the user before clearing one. A new worktree copies a build folder with
  `cp -c`, which takes no space: see `specs/README.md`.
- **Often on battery with nobody watching.** Start builds and tests through `tools/careful.sh`: one at a time, and none when
  battery or disk run low.
- The Metal toolchain is not installed, so `gpui_platform` needs `runtime_shaders`.
- Chromium is installed, Chrome is not. Use a temporary profile for comparisons.

## Working here

- `tools/run.sh` builds, signs and runs the app. The user starts it with `--release`, often
  while a session works. Don't stop or rebuild that copy. Always sign: an unsigned build makes
  macOS ask for Keychain access. `OXEL_READ_ONLY=1` blocks every change to GitHub.
- `OXEL_HOME=dir` gives a test its own cache. `OXEL_GITHUB=http://127.0.0.1:PORT` with
  `OXEL_FAKE_TOKENS=id:token` points it at `testkit`'s fake GitHub. `cargo run -p testkit
  --bin demo -- PORT` starts one with demo content, for the token `demo-1` of account 1.
  `OXEL_FAKE_SCOPES` says what that sign-in allows. `OXEL_DROP=file:folder` hands files to the first upload page, as if dropped.
- `tools/shot.sh` drives the app from a script and takes screenshots.
  `tools/measure.py` measures launch, memory and idle CPU, with `--demo` also ten tabs.
- Only `ui` uses gpui-kit's components. Other crates may use its GPUI part, because
  the derive macros need it.

- Login is tested through `spikes/login_check.py CLIENT_ID [ORG]`. It needs the user to
  approve a code on GitHub.
- Run benchmarks alone, with nothing else busy, and only if the build succeeded.
- Look at UI changes through gpui-kit's driver (see the notes), not by guessing.
- `spikes/` is throwaway. Copy ideas from it, don't depend on it.
- `spikes/data/` holds other people's comments and images. Keep it out of git.
