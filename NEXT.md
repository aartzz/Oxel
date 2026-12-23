# Next: past the old limits, then everything else

**Every feature that isn't built has a spec in [specs/](specs/README.md),** ready to start on: say "Build `specs/19-discussions.md`".

**Built so far** (23 December 2026):

- **Stage 1:** sign-in, several accounts, the local cache, themes, tabs, command palette,
  settings file, menu bar, CI. Selecting text survives scrolling.
- **Stage 2:** inbox with rules, snoozing, Mac alerts and a global shortcut. Pull requests
  and issues in full: reviews, suggestions, merging, merge queue, sub-issues, creating both.
- **Stage 3A:** files, blame, history, branches, tags, releases, compare, code search.
- **Stage 3B:** clones, staging by line, commits, stashes, branches, rebase, conflicts,
  checking out a pull request.
- **Stage 4:** Actions, customization and projects.
- **Finding the way as on github.com:** one header with menu, search, create and account
  buttons, the repository's own tabs below it, a home page, profiles with the contribution
  graph, stars and watching. Tabs sit in the title bar, on the same surface as the header.
- **github.com's sizes on every page:** the user found the proportions wrong, most of all on
  the repository page. The measures and shared pieces are in `docs/gpui-notes.md`, under
  "Sizes and spacing". New pages have to use them.
- **Customization:** an accent color in place of GitHub's green, on links too if wanted. 20
  themes besides GitHub's 14, each picked from a dropdown with a preview. A choice of the
  first tab and of what a new tab shows. Tried on the demo GitHub, not yet with several
  accounts.
- **A repository's pull requests and issues as on github.com:** lists with filter menus, checks,
  reviews and tasks, and a page whose top shrinks to a slim bar. What's left is below.
- **Projects:** lists for repositories, people and organizations, and a project's table, board and
  roadmap, with editing, dragging, adding items and drafts. **Only tried on the demo GitHub.**
- **A Follow button** that follows at once.

The demo column is from after projects were built, the inbox column from before the new header.
Measured on the M2 Pro with a release build and `tools/measure.py`:

| | Real inbox, 199 threads | Ten demo tabs | Target |
|---|---|---|---|
| Launch, median | 209 ms | 212 ms | 500 ms |
| Open a cached page, median | – | 23 ms | 50 ms |
| Memory | 102 MB | 110 MB | 250 MB |
| CPU when idle | 0.3% | 1.3%, it asks for news every second | 0.5% |

CI repeats the demo measurement and fails above the limits in `tools/measure.py`.
The program is 108 MB. About half of that is the grammars that color code.

## Next, in this order

**Two sessions work at once,** one on each track, without touching the same files. Each goes down its
list. The rules for them, battery and disk included, are in [specs/README.md](specs/README.md).

GitHub's API was checked from end to end on 23 December 2026. Much of what `PLAN.md` called impossible works now,
so that comes first.

| | Track A: conversations, people, the app | Track B: repositories, git, releases of Oxel |
|---|---|---|
| **1. Past the old limits** | [The gh login](specs/01-gh-login.md), [images in comments](specs/02-attachments.md), [Copilot agents](specs/04-copilot-agents.md), [diagrams, math, task lists](specs/08-rich-content.md), [views and fields of projects](specs/06-projects-editing.md), [projects in threads](specs/07-projects-in-threads.md), [live updates](specs/05-live-updates.md) | [Logs while a job runs](specs/03-step-logs.md) |
| **2. Planned before** | [Link-out counter](specs/47-link-out-counter.md), [writing](specs/11-writing.md), [discussions](specs/19-discussions.md), [gists](specs/20-gists.md), [wiki](specs/21-wiki.md) | [New repository and forks](specs/27-new-repository.md), [editing files](specs/09-editing-files.md), [releases](specs/28-releases.md), [file types](specs/30-file-types.md), [Actions extras](specs/38-actions-extras.md) |
| **3. Finishing what's there** | [Changed files](specs/14-changed-files.md), [reviews](specs/15-reviews.md), [issue relations](specs/12-issue-relations.md), [comment tools](specs/13-comment-tools.md), [labels and milestones](specs/17-labels-milestones.md), [lists](specs/18-lists.md), [stacks and merging](specs/16-stacks-and-merging.md) | [Code pages](specs/29-code-pages.md), [finding your way in code](specs/31-code-navigation.md), [activity and commits](specs/32-activity-commits.md) |
| **4. The long tail** | [Inbox](specs/22-inbox.md), [profile and account](specs/23-profile-account.md), [organizations](specs/24-organizations.md), [home and Explore](specs/25-home-explore.md), [search](specs/26-search.md) | [Insights](specs/33-insights.md), [security](specs/34-security.md), repository settings: [general](specs/35-settings-general.md), [rules](specs/36-settings-rules.md), [automation](specs/37-settings-automation.md), [packages](specs/39-packages.md), [Codespaces](specs/10-codespaces.md), then the git client: [remotes, submodules, LFS](specs/40-remotes-submodules-lfs.md), [history tools](specs/41-history-tools.md), [committing](specs/42-committing.md) |
| **5. The app and 1.0** | [Small conveniences](specs/43-conveniences.md), [palette and keys](specs/45-palette-keys.md), [Mac integration](specs/46-mac-integration.md), [accessibility](specs/48-accessibility.md), [Enterprise Server](specs/52-enterprise.md) | [Offline and full-text search](specs/44-offline.md), [speed and known gaps](specs/49-speed-gaps.md), [releasing Oxel](specs/50-releasing.md), [Windows and Linux](specs/51-windows-linux.md) |

**The user has to sign in again** before projects and the Follow button work: they need the scopes
`project` and `user:follow`. Until then those pages explain it and offer the sign-in. Spec 09 added
`workflow`, and 39 will add `read:packages`. If that is built before the user signs in, one sign-in is enough.

### Built from the specs

Each track writes only under its own name, so that the branches merge without trouble.

**Track A:** nothing yet.

**Track B:**

- [Logs while a job runs](specs/03-step-logs.md): each step's output as soon as the step is done, and a Follow switch. `LogView`
  puts the pieces together (`Log::with_step`), and the whole log replaces them. `tries.rs` says when to ask again for a log
  that isn't there yet. The demo's run 9003 has steps that end every few seconds.
- [New repository and forks](specs/27-new-repository.md): `views/src/repos/`. Forms for a new repository, an import and a
  folder of this Mac (`Route::NewRepo`, `Import`, `Publish`), the fork dialog, `Route::Forks`, and the bar on a fork's page
  (`code/fork_bar.rs`). `RepoName` is the owner and name with the look whether it's free, `Work` a list of steps by git and
  GitHub. A repository GitHub still fills is remembered with `Making`. git finds repositories through `repos::git_address`:
  with the fake GitHub that's the folder in `OXEL_GIT`, so nothing tried there reaches the real one.
- [Editing files](specs/09-editing-files.md): `views/src/files/`. Pages that write, upload and delete (`Route::EditFile`, `NewFile`,
  `UploadFiles`, `DeleteFile`), which share `Desk` (branch, rights, commit box) and the trait `Changes`. `CommitForm` is the box: it goes
  to the branch, to a new one with a pull request, or to a fork. Drafts and conflicts are in `edit.rs`. A page can ask before its tab
  closes with `Page::ask_before_closing`. `Document` draws GitHub's Markdown, also for the file viewer.

### Customization: what is left

The small conveniences the user was asked about (fonts, shortcuts and diffs on the settings page, dates, what lists show
first, the order of tabs) are in [spec 43](specs/43-conveniences.md). The user said on 23 December 2026 to build
everything that's planned, so all of them get built, with today's behavior as the default.

**How it works now,** for whoever changes it:

- **Accent** (`crates/ui/src/theme/accent.rs`): takes over `button_primary_*` and
  `contribution_default_bg_*`. Use those two for anything that should follow it, and
  `fg_open`, `fg_success` and the like for a green that says something. The progress bar of
  sub-issues stayed green.
- **Links and the accent:** the user wanted a setting for GitHub's blue, `theme.accent_links`,
  which is off from the start. With it on, `fg_link` and everything called `accent` follow:
  links, unread dots, selection, the focus ring. A blue that says something, such as a note
  next to a warning, is `fg_note`, `bg_note_muted` or `border_note_muted` and never changes.
- **Themes** (`schemes.rs` there): one more needs its twenty or so colors in `SCHEMES` and a
  line in `tools/themes/CREDITS.md`. `palette` works out the rest, and the tests fail if text
  can't be read.
- **First tab** (`crates/app/src/workspace/first.rs`): it stays within its own repository,
  profile or list and opens a tab for everything else, like a pinned tab in a browser. There
  is one inbox at most, in the first tab or in one that closes.
- New settings go in `crates/settings/src/lib.rs`. A missing or wrong value falls back to the
  default, and the settings page says so.

### Pull requests and issues: what is left

A repository's lists and the page of a single pull request or issue follow github.com since
23 December 2026. Compared with `cli/cli` in a browser that wasn't signed in, and tried on the
demo GitHub only.

**Left out,** with the spec that has it:

- The "Projects" filter and the sidebar's "Projects": 07.
- "Labels" and "Milestones" above the list open github.com: 17.
- The "Active" tab and the order "Best match": 18.
- **The changed files weren't compared closely.** GitHub has menus for commits, files and
  conversations above them: 14.

**To check with the user's real account, reading only:** whether GitHub shows more when
signed in, and how fast the lists are in a large repository.

**How it works now,** for whoever changes it:

- **Lists** (`crates/views/src/repo_list/`): `Route::Pulls` and `Route::Issues` open it when the
  search names one repository. The list across repositories is still `search.rs`. `terms.rs`
  reads and changes the words of a search, and the filter menus only change those words.
- **What GitHub is asked** (`crates/sync/src/lists.rs`): one request has the rows and both
  counts. Checks, tasks and stacks come in a second one, because GitHub takes twice as long for
  them. Its "11/11" leaves out skipped and older runs, so Oxel counts by itself.
- **The page's top** (`crates/views/src/thread/top.rs`): it's drawn over the content and moves
  out with it. The first row of every tab leaves room for it (`room`), and the slim bar shows
  once it's gone. A new tab needs that room too.
- The demo's lists have 42 made-up rows each. Those have no page of their own.

### Projects: what is left

**To check with the user's real account, reading only,** once they signed in again:

- Whether the queries answer as the demo does. GitHub accepts every field in them, but its `gh`
  login has no `project` scope, so nobody has seen an answer yet.
- Whether a view's `filter` works in `ProjectV2.items(query)`, with things such as `@me`,
  `@current` and `-status:Done`.
- How fast a large project is. Up to 2,000 items are loaded, 100 at a time, and it was only tried
  with 45.

**Never tried, not even on the demo:** editing a date or text cell in the table (no demo view has such a
column), "Show more" in a lane, more than 30 projects in a list.

**Left out.** [Spec 06](specs/06-projects-editing.md) has all of it, because GitHub's API can do more now:

- GitHub's API doesn't say which date fields a roadmap uses, nor the width of columns. Oxel guesses the
  dates by name, and "Date fields" changes them.
- "Set Status…" and the like in an item's menu open their picker in the middle of the window, not at the item.
- Closing a tab with unsaved text in a draft doesn't ask. Leaving the draft or the view does.
- If GitHub adds an item but refuses its field, the item shows without the value and without a message.
- Changing views, fields and options, charts, workflows, status updates and the archive open on
  github.com.
- Dragging rows in the table and bars in the roadmap.
- Fields that belong to the issue itself (`isIssueField`), assignees, labels and milestones can't be edited
  in a project. Open the issue for that.

**How it works now,** for whoever changes it:

- **What GitHub is asked** (`crates/sync/src/projects.rs`): the project with its fields and views, then
  its items by filter. GitHub filters, Oxel groups and sorts.
- **Changes** are `Action::Project`. They change every saved page of the project's items, whatever its
  filter. An added item has an id that starts with `pending:` until GitHub's answer is there.
- **The page** (`crates/views/src/project/`): `model.rs` groups and sorts, `ops.rs` decides what a drop
  changes, `dates.rs` does the roadmap's arithmetic. All three are plain functions with tests. `Layout` is worked out
  when something changes, never while drawing.
- `DEMO_SCOPES="repo"` makes the demo GitHub refuse projects, as GitHub does without the scope.

### How a page gets added

Actions is the best example to copy. Each step names its file for it.

1. What GitHub answers, as types: `crates/github/src/actions.rs`.
2. What to ask for, and changes as an `Action`: `crates/sync/src/actions.rs`, `action.rs`.
   Views never touch the network: they read the store and call `engine.want`.
3. The same answers from the demo GitHub, changes included:
   `crates/testkit/src/demo/actions.rs`. Tests are in `crates/sync/tests/actions.rs`.
4. The page: `crates/views/src/actions/`. A new `Route` in `route.rs` needs its address both
   ways, a title and an icon.
5. `Workspace::build` in `crates/app/src/workspace.rs` opens the page for its route.
6. `crates/views/src/nav.rs`: `repo_items` are the repository's tabs. `elsewhere` is the
   "More" menu with what opens on github.com. Move the entry from there.
7. Without the scope, offer `SignInAgain`, as `names_need_sign_in` in `profile.rs` does.

## Waiting for the user

- **Automatic updates and notarization** need a paid Apple Developer account. Until then
  Oxel only says that a newer version is out.
- **An organization that blocks Oxel.** Its pages explain why and link to the request.
  That was only tried on the demo GitHub. The `gh` fallback is spec 01.
- **Signing in again,** for projects and the Follow button.

## Known gaps

- An issue's page says "You're not receiving notifications" until the user subscribes there, even
  if they are subscribed. Only the query for pull requests asks for `viewerSubscription`. Spec 12 fixes it.

## Never tried

- Pressing the global shortcut while another app is in front, clicking a Mac alert
- Cloning through the form, opening an editor
- Every change to GitHub: only tried on the fake server, never on github.com
- Looking at the rebase and conflict pages, code search and pop-up notifications since the
  sizes changed

**Agreed with the user:** GPL-3.0-or-later. Commit locally and push to the private
`froziiik/Oxel` repository. With the user's real account, only read: no comments,
reviews, merges or marking as read. Test those against a fake server.

Update this file when something here is done.
