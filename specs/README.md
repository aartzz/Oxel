# Specs

One file per feature that isn't built yet, each about one session of work. Written 23 December 2026
against the code at `a2b099b` and against GitHub's API as it answered that day.

**To start:** open a session and say "Build `specs/19-discussions.md`". The spec, this page and
[docs/gpui-notes.md](../docs/gpui-notes.md) are all it needs.

**To start a whole track:** open a session with a worktree and say "Follow `specs/track-a.md`" or "Follow `specs/track-b.md`".

What is built and what isn't:

```bash
grep -H "^\*\*Status:" specs/*.md
```

## The two tracks

Two sessions can work at once, because the tracks touch different files. Each goes through its list
from the top. The order puts first what `PLAN.md` used to call impossible.

**Track A: conversations, people, the app itself**

| | |
|---|---|
| Past the old limits | [01 The gh login](01-gh-login.md), [02 Images in comments](02-attachments.md), [04 Copilot agents](04-copilot-agents.md), [08 Diagrams, math, task lists](08-rich-content.md), [06 Projects: views and fields](06-projects-editing.md), [07 Projects in threads](07-projects-in-threads.md), [05 Live updates](05-live-updates.md) |
| Planned before | [47 Link-out counter](47-link-out-counter.md), [11 Writing](11-writing.md), [19 Discussions](19-discussions.md), [20 Gists](20-gists.md), [21 Wiki](21-wiki.md) |
| Pull requests and issues | [14 Changed files](14-changed-files.md), [15 Reviews](15-reviews.md), [12 Issue relations and fields](12-issue-relations.md), [13 Comment tools](13-comment-tools.md), [17 Labels and milestones](17-labels-milestones.md), [18 Lists](18-lists.md), [16 Stacks and merging](16-stacks-and-merging.md) |
| People and finding things | [22 Inbox](22-inbox.md), [23 Profile and account](23-profile-account.md), [24 Organizations](24-organizations.md), [25 Home and Explore](25-home-explore.md), [26 Search](26-search.md) |
| The app | [43 Small conveniences](43-conveniences.md), [45 Palette and keys](45-palette-keys.md), [46 Mac integration](46-mac-integration.md), [48 Accessibility](48-accessibility.md), [52 Enterprise Server](52-enterprise.md) |

**Track B: repositories, git, releases of Oxel**

| | |
|---|---|
| Past the old limits | [03 Logs while a job runs](03-step-logs.md) |
| Repositories | [27 New repository and forks](27-new-repository.md), [09 Editing files](09-editing-files.md), [28 Releases](28-releases.md), [30 File types](30-file-types.md), [38 Actions extras](38-actions-extras.md), [29 Code pages](29-code-pages.md), [31 Finding your way in code](31-code-navigation.md), [32 Activity and commits](32-activity-commits.md) |
| Looking after a repository | [33 Insights](33-insights.md), [34 Security](34-security.md), [35 Settings: general and access](35-settings-general.md), [36 Settings: rules](36-settings-rules.md), [37 Settings: automation](37-settings-automation.md), [39 Packages](39-packages.md), [10 Codespaces](10-codespaces.md) |
| The git client | [40 Remotes, submodules, LFS](40-remotes-submodules-lfs.md), [41 History tools](41-history-tools.md), [42 Committing](42-committing.md) |
| The app | [44 Offline and full-text search](44-offline.md), [49 Speed and known gaps](49-speed-gaps.md), [50 Releasing Oxel](50-releasing.md), [51 Windows and Linux](51-windows-linux.md) |

**Files both tracks touch:** `route.rs`, `nav.rs`, `workspace.rs`, `action.rs`, `demo/mod.rs`. Only add
lines there, next to similar ones, and keep everything else in new files. Then merging is easy.

**What waits for spec 01:** track B needs it for parts of 09, 28 and 38, and for 35, 39 and 10. It's the first spec of track A. If it isn't in
your branch when you get there, build the rest, write in the `Status` line what's missing, and come back to it.

**Who may change the database:** only spec 44 adds a step to `STEPS` in `crates/store/src/schema.rs`. Steps are
counted by position, so two branches that each add one would break each other's caches. Everything else
fits in saved pages and `Store::set_setting`. Spec 52 needs a step too, long after 44 is merged.

## Rules for every spec

These hold for each spec, so the specs don't repeat them.

**How it's built**

- Follow "How a page gets added" in [NEXT.md](../NEXT.md#how-a-page-gets-added). Actions is the example to copy.
- Views never touch the network. They read the store and call `engine.want`. A change is an `Action`: it shows
  at once, waits in the outbox, and is taken back with a message if GitHub refuses.
- A new `Action` needs all of `apply`, `send`, `touches`, `repeatable` and, for deleting, `fine_if_gone`.
  `repeatable` is false for anything that would happen twice if it were sent twice, such as a comment.
- New GitHub addresses work both ways: `Route::url` and `Route::from_url`, with a line in the test
  `addresses_round_trip`. Some addresses are listed there as "opens in the browser". Move them.
- Move the page's entry out of `elsewhere` in `nav.rs`, and remove the button that opened github.com.
- Sizes, colors and shared pieces: "Sizes and spacing" in `docs/gpui-notes.md`, `views::bits`, `cx.palette()`.
  Look at the same page on github.com in Chromium, not signed in, before drawing it.
- Every page has four states besides the normal one: loading, empty, failed (`refused::failed`), and offline
  with what was saved.

**Permissions**

- A page that needs a missing scope explains it and offers `SignInAgain`. `Engine::has_scope` answers.
- A scope a planned feature needs is added to `SCOPES` in `crates/github/src/auth.rs` by the spec that needs it.
  Powerful ones (`delete_repo`, `admin:org`, `admin:public_key`, `admin:gpg_key`) are never in that list. They are
  asked for on their own, when the user first wants the feature: see spec 01.
- People without the right to do something don't see the button. GitHub says so with `viewerCan…` and
  `permissions`.
- Never print, log or save a token outside the Keychain.

**Testing**

- The demo GitHub in `crates/testkit/src/demo/` learns every new answer and change, a refusal included.
  A test in `crates/sync/tests/` covers each change: shown at once, sent once, taken back when refused.
- **With the user's real account, only read.** Every change is tried on the demo GitHub.
- Look at the page through `tools/shot.sh`, light and dark, at 1240 and 800 points wide.
- Before a commit: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, and the tests.

**Battery, disk and time**

The user is often away with the Mac on battery, and disk space is short.

- Start every build, test run and screenshot through `tools/careful.sh`. It lets one run at a time, uses fewer
  jobs on battery, and refuses below 25% battery or 6 GB of disk. If it refuses, commit what works and stop.
- While working, build and test only the crate you change: `tools/careful.sh cargo test -p sync`. The whole
  workspace once, before the commit. No release builds, except where a spec measures something.
- A new worktree starts with a copy of a build folder that takes no space of its own:
  `mkdir -p target && cp -cRp /Users/user/Oxel/.claude/worktrees/projects/target/debug target/debug`.
  Never build a second one from nothing.
- Delete build output only in your own worktree. Quit the demo server and the app when you're done looking.
- Nothing polls or waits in a loop.
- **Slow commands:** split them into parts that don't depend on each other. Builds still go one at a time, through
  `tools/careful.sh`.

**Gemini for the easy parts.** The user wants easy tasks given to `agy_run`, always with `model: "neon"` and
`thought_level: "medium"`.

- Good for it: made-up demo data, tests that follow an existing one, types from an answer of GitHub, tables of keys or
  file types, looking something up in the code, a second opinion on a finished diff.
- Not for it: `Client::open` and anything else around tokens and secrets, the outbox, database steps, commands of git that change
  a clone, dangerous settings, and how a page looks.
- Give it the spec, the file to copy from, and the exact files it may change. `cwd` is your worktree. It must not commit, push,
  build outside `tools/careful.sh`, or use the user's GitHub account.
- `deny_exec` isn't enforced on this Mac: it may run commands anyway. Look at `git status` afterwards.
- Read everything it wrote before you go on, and run the tests yourself. Its text is a claim, not a proof.
- Never give it a token, anything from `spikes/data/`, or content from the user's private repositories other than Oxel's code.

**Finishing one**

1. Change the spec's `Status` line: "built", the date, and what was left out or never tried.
2. In `NEXT.md`, add a line under your track in "Built from the specs", and correct what is no longer true.
   GPUI lessons that cost time go in `docs/gpui-notes.md`.
3. Commit on the track's branch. **Never credit Claude**, in no form. Push the branch: that is allowed.
4. Go on with the next spec of the track.

**Changing sessions.** A long conversation gets slow, expensive and forgetful. After two or three specs, or when
the context is about half full, finish the spec, commit, and start a fresh session for the rest of the track. It
works in the same worktree and on the same branch, so nothing is built again. Pass on: the track, the next spec,
what is unfinished, these rules, and that the user is away. In the Claude app that is `start_session` with
`initiation: "user_asked"` and `use_worktree: false`: the user asked for it on 23 December 2026. Then stop working on
the track yourself, and don't archive the old session, because the worktree would go with it.

**Questions.** Take the sensible default, write it in the spec's `Status` line, and go on. Only these wait for the
user: anything that changes their real account, spends money, or deletes something they made.

## Permissions a feature needs

The sign-in asks for `repo notifications read:org read:user project gist user:follow workflow` today. `repo` includes
security alerts and webhooks.

| Scope | For | Spec | Asked for |
|---|---|---|---|
| `workflow` | Editing files in `.github/workflows`, releases of commits that change them | 09, 28, 38 | At sign-in |
| `read:packages` | Packages | 39 | At sign-in |
| `write:packages`, `delete:packages` | Deleting and restoring them | 39 | On request |
| `codespace` | Codespaces | 10 | On request |
| `user` | Editing the profile, status, usage, blocking people | 23, 13 | On request |
| `write:org`, `admin:org`, `admin:org_hook` | Changing organizations and teams | 24, 13, 35 | On request |
| `admin:public_key`, `admin:gpg_key`, `admin:ssh_signing_key` | Adding and removing keys | 23 | On request |
| `delete_repo` | Deleting a repository | 35 | On request |

## What the `gh` command adds

The user is signed in to `gh`, which GitHub treats as its own app. Checked with version 2.106.0:

| What | Command | Spec |
|---|---|---|
| Uploading images and videos | `gh issue comment --attach`, also on `issue create`, `issue edit`, `pr create`, `pr edit` and `pr comment` | 02 |
| Organizations that block Oxel | `gh api` | 01 |
| Editing workflows before the new sign-in | `gh api`, its login has `workflow` | 09 |
| Copilot tasks without Copilot Business, and their logs | `gh agent-task` | 04 |
| News about a pull request as it happens | `gh event listen` | 05 |
| Connecting to a codespace | `gh codespace ssh`, `ports`, `logs`, `code`, `cp` | 10 |
| Checking where a build came from | `gh attestation verify`, `gh release verify-asset` | 28, 38 |

Everything else `gh` does, Oxel can do with its own login. The few commands left out on purpose: `alias`,
`config`, `completion`, `extension` and `skill`. They manage `gh` itself.

## What still can't be built

Checked against the whole API on 23 December 2026. These open in the browser, or are left out.

| What | Why |
|---|---|
| Copilot Chat in the app | No API for a conversation. `gh copilot` opens in the terminal instead |
| Marketplace, buying anything, sponsoring | Payments belong on github.com |
| Password, two-factor, sessions, passkeys | No API |
| "Saved" in the inbox | No API. Oxel keeps its own list |
| Creating polls and discussion categories, pinning a discussion | No API |
| Choosing pinned repositories on a profile, achievements | No API to change them |
| Changing saved replies | They can only be read |
| Uploading images into review comments, discussions and gists | `gh --attach` doesn't cover them |
| Output of a step that is still running | GitHub answers 404 until the step is done |

Not specs, because hardly anyone needs them in a desktop client: GitHub Classroom, migrations, GitHub Models,
managing GitHub Apps, private registries, Copilot seats, and everything for whole enterprises.
