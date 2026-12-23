# Next: pull requests, then projects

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

1. A repository's pull requests as on github.com. The user finds them inaccurate. Details
   below.
2. The rest of customization, once the user has answered the question below.
3. Projects: table, board, roadmap. Needs the `project` scope, so a new sign-in.
4. Discussions, wiki, gists. Gists need the `gist` scope.
5. Stage 5, the long tail. Profiles and stars from its list are already there.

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

### A repository's pull requests as on github.com

Asked for by the user on 23 December 2026. Compared that day with `cli/cli` on github.com,
in a browser that wasn't signed in. Signed in, GitHub may show more. Look again before
building, and check the result side by side.

**The list** (`crates/views/src/search.rs`) is what's most off. Oxel uses one layout for
everything, and it's the one of github.com/pulls, the list across all repositories. Inside a
repository GitHub has another one:

- **Top row:** the heading "All pull requests", then on the right "Labels" and "Milestones"
  with their counts, and "New pull request". No "Created", "Assigned", "Mentioned" and
  "Review requests" buttons: they belong to the list across repositories. Saving a search is
  Oxel's own and needs a quieter place.
- **Search field:** `is:pr state:open` with the values in blue. The repository isn't in the
  text. Oxel shows `repo:acme/rocket is:open`.
- **Head of the list:** "Open 81" and "Closed 4,879" with counts in pills and no icons. On
  the right the menus Author, Label, Projects, Milestones, Reviews, Assignee and the order,
  then a switch between roomy and compact rows. Oxel has "1 result" there, the order next to
  the search field, and no filter menus.
- **Second line of a row:** `#15427 · BagToad opened 10 hours ago`, the author's role as a
  pill ("Member", "Contributor", "Bot"), finished tasks ("2 of 6 tasks"), the state of the
  review ("Review required") and the checks ("✓ 11/11"). Oxel shows
  `#42 opened 3 days ago by ada` and nothing else.
- **Right side of a row:** linked issues, comments, assignees. Oxel lacks the linked issues.
- The icon lines up with the title. Oxel centers it in the row.
- The sizes are close already: rows of 65 to 67, buttons of 32, a heading of 20/30.

The REST search has no reviews or checks. GraphQL's `search(type: ISSUE)` has all of it in one
request: `authorAssociation`, `reviewDecision`, `statusCheckRollup`, `isDraft`,
`totalCommentsCount`, `closingIssuesReferences`. A second `search` in the same request with
only `issueCount` gives the other count. Two things need care: tasks have no field, so count
the checkboxes in `body`. And GitHub's "15/15" isn't `contexts.totalCount`, which said 40 for
the same pull request, 30 of them skipped.

The issue list shares this code. It wasn't compared yet, so do that too. The list across
repositories keeps today's layout.

**A single pull request** (`crates/views/src/thread/`) is closer. What differs:

- An address ending in `/files`, `/commits` or `/checks` opens the conversation. `from_url`
  in `route.rs` drops that part.
- The tabs are boxes joined to the line below. Oxel underlines the active one in orange.
- Five small squares follow "+306 −58". A button copies the branch name.
- A branch of the same repository shows without its owner: `bagtoad/fix-logout`, not
  `cli:bagtoad/fix-logout`. Oxel always shows `head.label`, which has the owner.
- Comments say "commented 10 hours ago" and have a small arrow toward the picture.
- Commits in the timeline come in groups ("added 4 commits 2 days ago") with the author's
  picture and the message in the code font. Oxel lists each with its author and time.
- When scrolling, one slim bar with state, title and branches stays. Oxel keeps the whole
  head and the tabs, which takes a lot of room.
- The sidebar has "Projects", and says "No one assigned", "None yet" and "No milestone".

Keep what's Oxel's own, such as "Check out".

The changed files weren't compared closely, only seen: GitHub has a file tree with a filter
on the left, and menus for commits, files and conversations above.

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
