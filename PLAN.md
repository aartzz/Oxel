# Oxel: plan

Written 23 December 2026. The name is Oxel.

A Mac app that replaces the browser tab for GitHub. It looks and behaves like
github.com, reads from a local cache instead of waiting on page loads, and
includes a full git client. Pure Rust, no webview, open source.

## Decisions

| Topic | Decision |
|---|---|
| UI | Rust with GPUI and gpui-kit. No Tauri: it always renders in a webview |
| Look | GitHub's layout, colors and icons, from Primer (MIT). Own name and app icon |
| Coverage | Fully native. What GitHub's API can't do goes through your `gh` login where that works, and opens in your browser otherwise |
| Git | Full client: staging, commits, rebase, conflicts, worktrees |
| Platform | macOS first. CI builds Windows and Linux from the start |
| Accounts | Several github.com accounts. Enterprise Server later |
| Everyday extras | Command palette and keys, smart inbox, offline cache |
| Customization | Themes, density, fonts, layout and shortcuts. No plugins |
| Capacity | You and Claude, full-time |

Confirmed on 23 December 2026:

- **License: GPL-3.0-or-later.** Anyone who distributes a modified Oxel must publish
  their source. Code from the Zed editor's GPL crates may be reused, with credit.
- **No server and no telemetry.** Everything runs on your machine.

A default I picked, easy to change now:

- **Plain tabs, no named workspaces or split panes.** You listed tab chaos as a
  weekly pain but skipped workspaces, so tabs restore after a restart. A click stays in
  its tab, as in a browser. From the inbox, a PR that is already open focuses its tab.

## What GitHub lets us do, and what it doesn't

Checked against the whole API and `gh` 2.106.0 on 23 December 2026. Most limits of the first plan are gone.

**Possible now, and first in line:**

| Feature | Before | Now | Spec |
|---|---|---|---|
| Logs of a running job | 404 until the whole job is done | Each step's log is there seconds after the step ends. Tried on four public repositories | [03](specs/03-step-logs.md) |
| Images and videos in comments | No documented API, built with `gh` | `gh issue comment --attach` and five commands like it, with write access | [02](specs/02-attachments.md) |
| Copilot agents | No public API confirmed | A public API for tasks, automations and agent merge. Starting a task needs Copilot Business, or goes through `gh agent-task` | [04](specs/04-copilot-agents.md) |
| Organizations that block Oxel | Ask for approval | The user's `gh` login, asked for once for each organization | [01](specs/01-gh-login.md) |
| Views, fields and status updates of projects | Browser | The API can change them. Sorting, grouping and charts stay on this Mac | [06](specs/06-projects-editing.md) |
| News about an open pull request | Asking again and again | `gh event listen` says when something happens, where GitHub has switched it on | [05](specs/05-live-updates.md) |
| Suggestions, editing files | Oxel's own commit | The same, for whole files and several at once | [09](specs/09-editing-files.md) |
| Home feed, Explore, usage | Little or no API | Events up to six hours late, topics, new and popular repositories, usage of the account | [25](specs/25-home-explore.md), [23](specs/23-profile-account.md) |
| Wiki | No API | Still none, so cloned as a git repository and drawn natively | [21](specs/21-wiki.md) |
| Code search | 10 a minute, default branch only, files under 384 KB | The same, so search in clones happens on this Mac | [31](specs/31-code-navigation.md) |

**Still not possible:** the output of a step that is running, Copilot Chat, "Saved" notifications (kept on this Mac), images in
review comments, discussions and gists, creating polls and discussion categories, pinned repositories, the Marketplace, payments, passwords and
two-factor. The full list with reasons is in [specs/README.md](specs/README.md#what-still-cant-be-built).

Every link-out uses the same visible button. A counter kept only on your machine
shows which gaps you hit most, which tells us what to build next ([spec 47](specs/47-link-out-counter.md)).

## Architecture

```
views  ──read──▶  store  ◀──write──  sync  ──▶  github  (REST + GraphQL)
  │              (SQLite)              │
  └── actions ──▶ outbox ──────────────┘
                                       └────▶  git     (local clones)
```

**The main rule: views never touch the network.** A page draws from the local
store at once, then updates when sync writes something newer. Speed and offline
support both come from this.

| Crate | Job |
|---|---|
| `app` | Windows, tabs, menus, alerts, updates |
| `ui` | Theme, icons, components. The only crate that touches gpui-kit directly |
| `views` | One module per GitHub page |
| `store` | SQLite, full-text search, change notifications to views |
| `sync` | Polling, prefetching, rate budget, outbox |
| `github` | API client, login, feature flags per server |
| `git` | Reads, writes, file watching |
| `render` | GitHub HTML, diffs, syntax highlighting |

### Login

- **OAuth app with device flow.** It needs no client secret, so it is safe in an
  open source app. Tokens live in the macOS Keychain.
- **Not a GitHub App:** the docs exclude those tokens from notifications. They
  exclude OAuth tokens too, but Oxel's own login and `gh` both read them in tests.
- **Refresh tokens from day one.** From 5 January 2027, newly registered apps only
  get expiring tokens: 8 hours, renewable for up to 6 months without use. Renewing
  needs no client secret, but it ends the old token at once. So one place renews, and
  the new token is saved to the Keychain before anything uses it.
- **Fallback for blocked organizations.** New organizations block unapproved OAuth
  apps by default. The app detects this, offers the approval request, and lets
  you use your `gh` login instead ([spec 01](specs/01-gh-login.md)). GitHub's docs exempt its own apps, including
  `gh`, from that block. Classic tokens also work unless the organization has
  turned them off.
- **Permissions grow with use.** The sign-in asks for what the everyday pages need. Powerful ones, such as
  deleting a repository or changing keys, are asked for when you first want the feature.
- **The `gh` login is only used through the `gh` command.** Oxel never keeps its token.
- **Organizations with SAML single sign-on** need an active SSO session when you
  authorize the app, so login opens that page first.

### Sync and rate limits

- Each user gets 5,000 REST requests and 5,000 GraphQL points an hour, shared with
  other tools acting as that user. Background sync stops at half, so your clicks
  always have room.
- Unchanged responses (304) are free, so polling uses conditional requests.
- The inbox polls every 60 seconds, as GitHub asks. The PR you are looking at
  refreshes faster, and faster still while checks run.
- Writes go one at a time, a second apart, and show in the UI immediately. If
  GitHub rejects one, the change rolls back and your text is kept.
- Hovering or selecting an item prefetches it.

### Git engine

- **Reads** use `gix`, in process and fast.
- **Writes** use your installed `git`, so hooks, signing, LFS and credentials work
  exactly as in your terminal.
- **Undo:** the app records branch positions before each operation. Uncommitted
  changes are snapshotted before anything that could discard them.
- **Force push** always uses `--force-with-lease` and asks first.
- **PR diffs come from local git when the repo is cloned.** That avoids rate limits
  and the API's cut-off on large diffs. Pinned repos without a clone get a small
  background clone managed by the app.

### Rendering

- GitHub returns comments and READMEs as finished HTML. We draw that HTML natively,
  so mentions, references and emoji match the site.
- We need our own HTML renderer. gpui-kit's has no checkboxes, collapsible sections
  or GitHub code colors. The Stage 0 prototype is the starting point.
- Comments are drawn block by block, not whole, so long ones scroll smoothly.
- Images are cached as files, because links to private images expire. They are
  shrunk to display size first, and dropped from memory when off screen.
- Badges (SVG) are converted to images outside GPUI's SVG path, which loads every
  system font.
- Diff lines are cut at 2,000 characters, with a way to show the rest.
- Diffs and long lists only draw visible rows. Highlighting runs off the main
  thread, visible lines first.
- Mermaid and math use Rust libraries if they prove good enough. Until then the
  source is shown. Videos open in the system player.

## Performance targets

These are goals for the finished app. [STAGE0.md](STAGE0.md) has the prototype
measurements behind them.

| Measure | Target |
|---|---|
| Launch to a usable inbox | Under 500 ms |
| Open a cached page | Under 50 ms |
| Scroll a 50,000-line diff | No dropped frames at 120 Hz |
| Memory, 10 tabs open | Under 250 MB |
| CPU when idle | Under 0.5% |

CI runs these as benchmarks and fails on a regression.

## Everyday extras

**Command palette and keys**
- `Cmd+K` finds any repo, PR, issue, branch, file or action, from cache first.
- GitHub's own shortcuts work as they do on the site.
- A global hotkey opens the app from anywhere. Pasting a GitHub URL goes to the page.

**Smart inbox**
- One inbox for all accounts, grouped by PR or issue, showing why you got each item.
- Rules match on repo, reason, author, label or CI result. They can archive,
  snooze, highlight or alert.
- By default, Mac alerts fire only for review requests, mentions and failed checks
  on your own PRs.
- Rules preview what they would catch before you turn them on.

**Offline**
- Everything you opened, plus pinned repos, stays readable and searchable.
- Comments and reviews written offline wait in an outbox until you confirm sending.
  If the thread changed meanwhile, you see that first.
- Signing out deletes that account's cache.

**Customization**
- All of GitHub's themes, including dimmed, high contrast and colorblind. Also well-known
  ones such as Catppuccin, Darcula and Nord. Light and dark are each picked from a dropdown
  that previews the theme.
- An accent color in place of GitHub's green on buttons, the contribution graph and similar
  marks. Green stays where it has a meaning, such as an open pull request.
- The first tab, which doesn't close, and what a new tab shows are up to the user.
- Custom theme files, density, fonts, sidebar order and every shortcut, in one
  settings file that reloads live and can sync through your dotfiles.

## Stages

There are no dates. Stage 0 gives us the first real pace to estimate from. Each
later stage ends with something you use daily.

### Stage 0: prove the risky parts (done)

Results are in [STAGE0.md](STAGE0.md). GPUI stays.

Throwaway code that answers four questions:

1. Can GPUI scroll a highlighted 50,000-line diff within the targets?
2. Do 50 real comments and READMEs look right when drawn natively?
3. Does our own OAuth app reach notifications, and what happens in an organization
   that blocks it? Does the `gh` login get through?
4. How much memory does it use, compared with the same pages in Chrome?

**Done when:** all four have measured answers. If 1 or 2 fails, we revisit GPUI
before any real code exists.

### Stage 1: foundation (built)

Login with several accounts, store, sync, rate budget, themes, tabs, command
palette, settings file, signed builds, automatic updates, CI on all three systems.

Also carried over from Stage 0: selecting text must survive scrolling its start off
screen, memory is tracked in CI from the first page, and login is tested against an
organization that blocks Oxel, for both reading and commenting.

**Done when:** your real inbox loads instantly, works offline and survives a restart.

### Stage 2: daily loop, first public alpha (built)

- Inbox with rules, Mac alerts, global hotkey
- PR lists with GitHub's search syntax and saved filters
- PR page: conversation, commits, checks, files, viewed state, line comments,
  suggestions, reviews, merge, auto-merge, merge queue
- Creating PRs. Issues in full, including sub-issues, types, labels and milestones

**Done when:** you go a full work week without opening the browser for a PR or issue.

After this, two tracks run in parallel. They share only the `git` and `ui` crates.

### Stage 3A: code browsing (built)

Repo home, file tree, code view, blame, history, branches, compare, commits,
releases, tags, local and API code search.

**Done when:** you can explore an unfamiliar repo without the browser.

### Stage 3B: git client (built)

1. Find clones, check out a PR in one key, open a file at its line in your editor,
   worktrees
2. Status, staging by file, hunk and line, commit, amend, signing, stash
3. Fetch, pull, push, branches, history graph
4. Merge, conflict resolver, cherry-pick, interactive rebase, undo

**Done when:** you go from an issue to a merged PR without leaving the app, apart
from your editor.

### Stage 4: Actions and planning

- Actions: runs, jobs, logs, re-run, cancel, manual triggers, deployment approvals (done)
- Customization: accent color, more themes with a preview, the first tab, the new tab (done).
  Small conveniences are still to be chosen, see [NEXT.md](NEXT.md)
- A repository's pull requests as on github.com: the list with its filter menus, checks and
  reviews, the same for issues, and the details of a single one (done). What's left is in
  [NEXT.md](NEXT.md)
- Projects: table, board and roadmap views (done). Views, fields and status updates: [06](specs/06-projects-editing.md),
  in issues and pull requests: [07](specs/07-projects-in-threads.md)
- What the API didn't allow before: [01](specs/01-gh-login.md) to [05](specs/05-live-updates.md), [08](specs/08-rich-content.md)
- [Writing](specs/11-writing.md), [discussions](specs/19-discussions.md), [gists](specs/20-gists.md), [wiki](specs/21-wiki.md)
- The rest of pull requests and issues: [12](specs/12-issue-relations.md) to [18](specs/18-lists.md)

**Done when:** a week of work needs the browser only for what the table above calls impossible.

### Stage 5: the long tail

- **Repositories:** [creating and forking](specs/27-new-repository.md), [releases](specs/28-releases.md), [editing files](specs/09-editing-files.md),
  [code pages](specs/29-code-pages.md), [file types](specs/30-file-types.md), [code navigation](specs/31-code-navigation.md),
  [activity](specs/32-activity-commits.md), [Actions extras](specs/38-actions-extras.md)
- **Looking after them:** [insights](specs/33-insights.md), [security](specs/34-security.md), [settings](specs/35-settings-general.md) with
  [rules](specs/36-settings-rules.md) and [secrets, environments, webhooks](specs/37-settings-automation.md), [packages](specs/39-packages.md), [Codespaces](specs/10-codespaces.md)
- **People:** [inbox](specs/22-inbox.md), [profile, lists, keys](specs/23-profile-account.md), [organizations and teams](specs/24-organizations.md),
  [home and Explore](specs/25-home-explore.md), [search](specs/26-search.md)
- **Git client:** [remotes, submodules, LFS](specs/40-remotes-submodules-lfs.md), [history tools](specs/41-history-tools.md), [committing](specs/42-committing.md)

The link-out counter may change the order.

**Done when:** "More" in a repository's tabs is empty.

### Stage 6: 1.0

[Small conveniences](specs/43-conveniences.md), [offline and full-text search](specs/44-offline.md), [palette and keys](specs/45-palette-keys.md),
[Mac integration](specs/46-mac-integration.md), [accessibility](specs/48-accessibility.md), a [performance pass](specs/49-speed-gaps.md), docs and
[releasing](specs/50-releasing.md), then [Windows and Linux](specs/51-windows-linux.md), then [Enterprise Server](specs/52-enterprise.md).

**Done when:** a stranger can install Oxel, sign in and stay up to date, and the targets above hold with everything built.

## Risks

| Risk | Response |
|---|---|
| **Scope.** Two products at once is the likeliest way this fails | Stage 2 ships before the git client starts. If pace slips, cut 3B steps 3 and 4 first, since your terminal already covers them |
| Memory reached 266 MB in Stage 0 after viewing many images, over the 250 MB target | Shrink images before caching, cap what stays in memory, measure in CI |
| GPUI is pre-1.0 and changes often | Pin the version, upgrade once per stage, keep gpui-kit behind the `ui` crate |
| Screen reader support in GPUI is unfinished ([tracking issue](https://github.com/zed-industries/gpui/issues/679)) | Label every component from the start, test with VoiceOver each stage |
| GitHub objects to the look | No GitHub logo or Octocat as branding, own name and icon, clear "not affiliated" notice. Get legal advice before ever charging money |
| A git bug loses someone's work | Undo and snapshots come before any destructive command. Tests run against generated repos |
| Similar apps exist: [Reviu](https://github.com/reviu-dev/reviu), [Pinchline](https://github.com/0xmmhh/pinchline) | Both focus on code review. Ours covers all of GitHub and is fully open source |

## Still open

1. **Apple Developer account.** Needed by the end of Stage 1 for signed builds.
2. **An organization that blocks Oxel**, to test login against in Stage 1, and the `gh` fallback of spec 01.
3. **Copilot and live events:** which of them the user's account has. Oxel finds out by reading, and hides what isn't there.
