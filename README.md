<div align="center">

<img src="assets/icon.webp" width="144" alt="Oxel's icon: a branching commit graph inside a gear">

# Oxel

**A fast, native Mac app for GitHub, with a full git client built in.**

[![CI](https://github.com/froziiik/Oxel/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/froziiik/Oxel/actions/workflows/ci.yml)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](LICENSE)
![macOS 13 or later](https://img.shields.io/badge/macOS-13%2B-black?logo=apple)
![Written in Rust](https://img.shields.io/badge/Rust-GPUI-d9512c?logo=rust)

[Features](#features) · [Build it](#build-it) · [Privacy](#privacy) · [Contributing](#contributing)

</div>

Oxel replaces the browser tab you keep open for GitHub. It looks and works like github.com, but pages come from a
cache on your Mac, so they open at once and stay readable offline. It's written in Rust with
[GPUI](https://www.gpui.rs) and has no webview.

- **Quick.** With ten tabs open on an M2 Pro: 0.2 seconds to launch, 23 ms to open a cached page, 110 MB of memory.
- **One inbox** for all your accounts, with rules, snoozing and Mac alerts.
- **From issue to merged pull request** without leaving the app, apart from your editor.

> [!WARNING]
> Oxel is early software and has no release yet. Everything that changes something on GitHub has been tested against a
> fake GitHub server, but hardly at all against github.com.

## Features

What GitHub offers, and where Oxel stands. Anything Oxel doesn't have yet opens in your browser.

### ✅ Available

| Area | What works |
|---|---|
| **Inbox** | Notifications of all accounts in one list, rules, search, saved filters, snoozing, mark as read or done, unsubscribe, Mac alerts |
| **Pull requests** | Lists with GitHub's search and filter menus, creating, conversation, commits, checks, changed files side by side or unified, viewed marks, comments on lines, suggestions, reviews, reviewers, drafts, changing the base, updating the branch |
| **Merging** | Merge, squash, rebase, auto-merge, merge queue, deleting and restoring the branch |
| **Issues** | Lists, creating from templates, comments, reactions, labels, assignees, milestones, types, sub-issues, closing with a reason, locking, pinning |
| **Projects** | Lists, table, board and roadmap views, editing fields, dragging cards, adding items, drafts, archiving items |
| **Actions** | Runs, jobs, logs, starting a workflow by hand, re-running, cancelling, approving deployments, switching workflows on or off, deleting artifacts |
| **Code** | Repository page, files, README, highlighting, blame, history, commits, branches, tags, releases (reading), compare, code search |
| **People** | Profiles with the contribution graph, repositories, stars, followers, an organization's people, following, starring, watching |
| **Git client** | Cloning, finding clones, staging by file, hunk or line, commit, amend, stash, branches, tags, worktrees, fetch, pull, push, history graph, merge, conflicts, cherry-pick, revert, interactive rebase, undo, checking out a pull request |
| **The app** | Several accounts, tabs that survive a restart, command palette, global shortcut, all 14 GitHub themes and 20 others, accent color, settings file that reloads by itself |

### 🚧 Coming later

**Being worked on now**

| Area | What's coming |
|---|---|
| **Copilot agents** | Giving Copilot a task or an issue, asking it for a review, following its log |
| **Comments** | Pasting or dropping images and videos |
| **Repositories** | Creating, forking, syncing a fork, publishing a local folder |
| **Files** | Editing, uploading and deleting files without a clone |
| **Actions** | Logs while a job is still running |
| **Organizations** | Opening the ones that block Oxel, through your `gh` login |

**Planned**

| Area | What's coming |
|---|---|
| **Writing** | Preview, saved replies, slash commands, Mermaid diagrams, math, videos, clickable task lists |
| **Pull requests** | Stacks, a review shared with github.com, code owners, hiding whitespace, image and rich diffs, very large pull requests, live updates |
| **Issues** | Blocked by and blocking, duplicates, linked branches, issue fields, transferring, deleting, changing many at once, pages for labels and milestones |
| **Comments** | Hiding, pinning, edit history, blocking people |
| **Projects** | Creating and copying projects, changing views and fields, status updates, projects in the sidebar of issues and pull requests |
| **Discussions** | Reading, writing, answers, voting in polls |
| **Gists and wikis** | Reading, writing and history |
| **Releases** | Writing and publishing, uploading and downloading files |
| **Code** | Jump to definition, instant search in clones, more file types such as PDF, CSV and notebooks, commit comments, activity, deployments |
| **Actions** | Graph of a run, caches, downloading artifacts, editing workflows, attestations |
| **Search** | One search for repositories, people, commits, topics and discussions |
| **Home** | Activity feed, Explore, topics, new and popular repositories |
| **Your account** | Editing your profile, status, star lists, SSH and GPG keys, usage |
| **Organizations** | Teams, managing people, settings |
| **Insights** | Contributors, commit activity, traffic, dependency graph, community standards |
| **Security** | Dependabot, code scanning and secret scanning alerts, advisories |
| **Repository settings** | General, access, branch protection, rulesets, secrets, variables, environments, runners, webhooks, deploy keys, Pages |
| **Packages** | Browsing, versions, deleting and restoring |
| **Codespaces** | Creating, starting, stopping, opening in an editor or terminal |
| **Git client** | Managing remotes, submodules, LFS, bisect, reflog, searching the history, commit signing options |
| **The app** | Full-text search offline, sending changes made offline when you say so, all of GitHub's keyboard shortcuts, several windows, Spotlight, VoiceOver, signed releases with updates |
| **Platforms** | Linux and Windows, then GitHub Enterprise Server and `ghe.com` |

### ❌ Not planned

| What | Why |
|---|---|
| Copilot Chat | GitHub has no API for it |
| Password, two-factor, passkeys, sessions | No API, and they belong on github.com |
| Marketplace, Sponsors, billing and payments | Payments belong on github.com |
| Creating polls and discussion categories, pinning discussions | No API |
| Choosing pinned repositories, achievements | No API |
| Changing saved replies | The API can only read them |
| Images in review comments, discussions and gists | No way to upload them outside github.com |
| Output of a step while it's running | GitHub only gives out a step's log once the step is done |
| Creating project workflows, project charts | No API |
| Classroom, GitHub Models, migrations, managing GitHub Apps, private registries, Copilot seats, administering an enterprise | Rarely needed in a desktop app |

If GitHub adds an API for one of these, it can move up. Oxel itself won't get a webview or a plugin system.

## Build it

There's nothing to download yet. To build Oxel you need macOS 13 or later, [stable Rust](https://rustup.rs), git, and
Apple's command line tools (`xcode-select --install`).

```bash
git clone https://github.com/froziiik/Oxel.git
cd Oxel
tools/run.sh --release
```

That builds the app, signs it for your Mac and starts it. You sign in through github.com with a code, so Oxel never sees
your password.

**To look around without an account,** start the fake GitHub server with its demo content:

```bash
cargo run -p testkit --bin demo -- 4810
```

Then start Oxel in a second terminal, with a cache of its own:

```bash
OXEL_HOME=/tmp/oxel-demo OXEL_GITHUB=http://127.0.0.1:4810 OXEL_FAKE_TOKENS=1:demo-1 tools/run.sh
```

`OXEL_READ_ONLY=1` blocks every change to GitHub, if you'd rather try your real account that way first.

## Privacy

Oxel has no server and no telemetry. It talks to GitHub directly, and loads the images that pages contain. Your sign-in
is kept in the macOS Keychain, and the cache stays on your Mac. Signing out deletes that account's cache.

## Contributing

Bug reports and ideas are welcome in the [issues](https://github.com/froziiik/Oxel/issues). Before you send a pull
request, run what CI runs:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

One rule shapes the code: pages never touch the network. They read from a local store, which a sync engine fills in the
background. If you work on the interface, [docs/gpui-notes.md](docs/gpui-notes.md) will save you time.

## License

[GPL-3.0-or-later](LICENSE). GitHub's colors and icons come from [Primer](https://github.com/primer) (MIT), and the
other themes are credited in [tools/themes/CREDITS.md](tools/themes/CREDITS.md).

Oxel is an independent project. It isn't affiliated with or endorsed by GitHub.
