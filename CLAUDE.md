# Oxel

A native Mac app that replaces the browser tab for GitHub: GitHub's look, a local
cache, and a full git client. Rust and GPUI, no webview, open source. The user builds it
full-time with Claude.

## Read first

1. `NEXT.md`: what to build now.
2. `PLAN.md`: decisions, architecture, performance targets, stages.
3. `STAGE0.md`: what the prototypes measured, and what is still open.
4. `docs/gpui-notes.md`: GPUI lessons that cost time to learn. Read it before writing UI.

## Where things stand (23 December 2026)

- Stage 0 is done. Verdict: keep GPUI.
- **Stages 1 to 3 are built, and Actions from Stage 4.** `NEXT.md` says what is left and
  what was never tried. App code is in `crates/`.
- The repository is private: `froziiik/Oxel` on GitHub. Pushing there is allowed.

## Decided by the user, don't reopen

- Pure GPUI. No Tauri, no webview, no plugin system.
- The look follows GitHub closely. No GitHub logo or Octocat as branding.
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
- Device flow works. Scopes: `repo notifications read:org read:user`. Without the last one
  GitHub only counts a person's contributions to private repositories and doesn't name them.
  Add `workflow`, `project`, `gist` and `read:packages` only when a feature needs them.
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

- M2 Pro, 16 GB RAM, 120 Hz display. Disk space is tight, about 14 GB free.
- The Metal toolchain is not installed, so `gpui_platform` needs `runtime_shaders`.
- Chromium is installed, Chrome is not. Use a temporary profile for comparisons.

## Working here

- `tools/run.sh` builds, signs and runs the app. Always sign: an unsigned build makes
  macOS ask for Keychain access. `OXEL_READ_ONLY=1` blocks every change to GitHub.
- `OXEL_HOME=dir` gives a test its own cache. `OXEL_GITHUB=http://127.0.0.1:PORT` with
  `OXEL_FAKE_TOKENS=id:token` points it at `testkit`'s fake GitHub.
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
