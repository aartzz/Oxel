# Next: projects

**Built so far** (23 December 2026):

- **Stage 1:** sign-in, several accounts, the local cache, themes, tabs, command palette,
  settings file, menu bar, CI. Selecting text survives scrolling.
- **Stage 2:** inbox with rules, snoozing, Mac alerts and a global shortcut. Pull requests
  and issues in full: reviews, suggestions, merging, merge queue, sub-issues, creating both.
- **Stage 3A:** files, blame, history, branches, tags, releases, compare, code search.
- **Stage 3B:** clones, staging by line, commits, stashes, branches, rebase, conflicts,
  checking out a pull request.
- **Stage 4:** Actions and customization, see the last point here.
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

The demo column is from after the new header and tabs, the inbox column from before.
Measured on the M2 Pro with a release build and `tools/measure.py`:

| | Real inbox, 199 threads | Ten demo tabs | Target |
|---|---|---|---|
| Launch, median | 209 ms | 203 ms | 500 ms |
| Open a cached page, median | – | 18 ms | 50 ms |
| Memory | 102 MB | 112 MB | 250 MB |
| CPU when idle | 0.3% | 1.5%, it asks for news every second | 0.5% |

CI repeats the demo measurement and fails above the limits in `tools/measure.py`.
The program is 108 MB. About half of that is the grammars that color code.

## Next, in this order

1. The rest of customization, once the user has answered the question below.
2. Projects: table, board, roadmap. Needs the `project` scope, so a new sign-in.
3. Discussions, wiki, gists. Gists need the `gist` scope.
4. Stage 5, the long tail. Profiles and stars from its list are already there.

**Ask the user before starting on projects:** adding `project` and `gist` together means one
new sign-in for all of Stage 4 instead of two. `user:follow`, for the Follow button, could
join them.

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

- The "Projects" filter and the sidebar's "Projects" need the `project` scope. They come with
  projects.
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

### Starting on projects

Checked against GitHub's GraphQL schema on 23 December 2026:

- `Repository`, `User` and `Organization` have `projectsV2` and `projectV2(number)`.
- `ProjectV2.views` gives each view's `layout` (`TABLE_LAYOUT`, `BOARD_LAYOUT`,
  `ROADMAP_LAYOUT`), `filter`, `fields`, `groupByFields`, `verticalGroupByFields` (a board's
  columns) and `sortByFields`.
- `ProjectV2.items` takes a `query`. Try whether a view's `filter` works there. Then GitHub
  does the filtering and Oxel only groups and sorts.
- Changes: `updateProjectV2ItemFieldValue`, `clearProjectV2ItemFieldValue`,
  `updateProjectV2ItemPosition`, `addProjectV2ItemById`, `addProjectV2DraftIssue`,
  `archiveProjectV2Item`, `deleteProjectV2Item`.
- The user's `gh` login sees no projects on their account, but it lacks the scope, so that
  proves nothing. The demo GitHub needs projects of its own either way.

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
- **A Follow button.** It needs the `user:follow` scope, so a new sign-in. Until then the
  button opens github.com.

## Known gaps

- A change to an issue or pull request that GitHub refuses, such as a lock, stays on the page
  until the page is fetched again, up to a minute later. The error shows at once. `send_one` in
  `crates/sync/src/action.rs` fetches again only for stars, watching and Actions.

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
