# Next: discussions, wiki, gists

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

1. The rest of customization, once the user has answered the question below.
2. Discussions, wiki, gists. The sign-in asks for the `gist` scope already.
3. Stage 5, the long tail. Profiles and stars from its list are already there.

**The user has to sign in again** before projects and the Follow button work: they need the scopes
`project` and `user:follow`. Until then those pages explain it and offer the sign-in.

### Customization: what is left

**A question for the user,** asked on 23 December 2026 and not answered yet: which of these
small conveniences do they want? They are ideas, not decisions.

- Fonts for the interface and for code, and keyboard shortcuts, on the settings page. Both
  only work through the settings file today.
- Whether tabs come back after a restart
- Unified or split diffs as the default, tab width, wrapping long lines
- The merge method that's selected first
- Dates as "3 days ago" or in full
- What the pull request and issue lists show first
- The order of the repository's tabs, and hiding the ones never used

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

**Left out:**

- The "Projects" filter and the sidebar's "Projects". The scope is there now, they aren't built.
- "Labels" and "Milestones" above the list open github.com. Oxel has no such pages.
- The "Active" tab and the order "Best match".
- **The changed files weren't compared closely.** GitHub has menus for commits, files and
  conversations above them.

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

**Left out:**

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

### Starting on discussions, wiki and gists

Discussions are in GraphQL too, with changes. Gists are REST only. A wiki has no API: clone
`REPO.wiki.git` and draw it.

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
  That was only tried on the demo GitHub. The `gh` fallback isn't built.
- **Signing in again,** for projects and the Follow button.

## Known gaps

- An issue's page says "You're not receiving notifications" until the user subscribes there, even
  if they are subscribed. Only the query for pull requests asks for `viewerSubscription`.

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
