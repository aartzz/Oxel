# Next: customization, then projects

**Built so far** (23 December 2026):

- **Stage 1:** sign-in, several accounts, the local cache, themes, tabs, command palette,
  settings file, menu bar, CI. Selecting text survives scrolling.
- **Stage 2:** inbox with rules, snoozing, Mac alerts and a global shortcut. Pull requests
  and issues in full: reviews, suggestions, merging, merge queue, sub-issues, creating both.
- **Stage 3A:** files, blame, history, branches, tags, releases, compare, code search.
- **Stage 3B:** clones, staging by line, commits, stashes, branches, rebase, conflicts,
  checking out a pull request.
- **Stage 4:** Actions only.
- **Finding the way as on github.com:** one header with menu, search, create and account
  buttons, the repository's own tabs below it, a home page, profiles with the contribution
  graph, stars and watching. Tabs sit in the title bar, on the same surface as the header.
- **github.com's sizes on every page:** the user found the proportions wrong, most of all on
  the repository page. The measures and shared pieces are in `docs/gpui-notes.md`, under
  "Sizes and spacing". New pages have to use them.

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

1. Customization: accent color, themes, first tab, new tab. The user chose to have it first.
   Details below.
2. Projects: table, board, roadmap. Needs the `project` scope, so a new sign-in.
3. Discussions, wiki, gists. Gists need the `gist` scope.
4. Stage 5, the long tail. Profiles and stars from its list are already there.

**Ask the user before starting on projects:** adding `project` and `gist` together means one
new sign-in for all of Stage 4 instead of two. `user:follow`, for the Follow button, could
join them.

### Customization

The user asked for this on 23 December 2026. None of it is built.

**1. An accent color.** It replaces GitHub's green on buttons and on marks that only
decorate. Green stays where it means something.

- Takes the accent: primary buttons (`button_primary_*`), the contribution graph (`levels` in
  `crates/views/src/profile/calendar.rs`, fixed greens today) and the bars in the
  contribution activity (`profile.rs`).
- Stays green: open pull requests and issues, passed checks, approvals, "ready to merge",
  added lines, staged files. These are `fg_open`, `bg_open_*`, `fg_success`,
  `bg_success_*` and the diff colors.
- To settle by looking at it: the progress bar of sub-issues, and whether GitHub's blue
  (links, unread dots, selection, focus ring) follows the accent too. The user only named
  the green.
- The default stays GitHub's green. Offer a row of colors and one of the user's own.
- Text on the accent needs a contrast of 4.5:1 in every theme, so work out black or white
  from the color. Hover and pressed shades and the graph's five steps come from it too.
- `cx.palette()` gives a `&'static Palette` today. With an accent it's no longer one of the
  fixed ones, so `Current` in `crates/ui/src/theme/mod.rs` has to own a changed copy.

**2. Themes picked from a dropdown, with a preview.** One dropdown for light and one for
dark, instead of today's cards with three dots (`theme_picker` in
`crates/views/src/settings_page.rs`). The preview shows a small piece of Oxel in that theme:
tabs and header, a list row with an open and a merged pull request, a primary button in the
accent, a few lines of a diff. It follows the entry under the pointer or the arrow keys,
before anything is chosen. It has to draw from a given `&Palette`, not from `cx.palette()`.

**3. More themes.** Named by the user: Catppuccin, Darcula, Nord "etc". Suggested besides
those: Dracula, Gruvbox, Solarized, Tokyo Night, Rosé Pine, One Dark.

- Today there are GitHub's 14, in `crates/ui/src/theme/palettes.rs`. That file is generated
  by `tools/primer/generate.py`, so the new ones go in a file of their own.
- A `Palette` has over 100 colors and these themes define about 20. Write one function that
  derives the rest, and check the contrast of text in a test.
- Code colors come from the same palette (`prettylights_*`). The colors of Actions logs are
  fixed in `crates/views/src/actions/log_view.rs` and should follow the theme too.
- Check each theme's license and credit it, as `tools/primer/LICENSE` does.

**4. Choosing the first tab,** the one that doesn't close. It's always the inbox today.
Offer inbox, home, pull requests, issues, the user's profile, or a repository.

- The rule sits in `crates/app/src/workspace.rs` (`places`, `open`, `close`, `save`,
  `GoToInbox`) and in `workspace/tabs.rs` (`pinned`, moving tabs).
- If the first tab is something else, the inbox opens in a tab of its own that closes like
  any other. Alerts (`alerts.rs`) and the header's inbox button have to find it there.

**5. Choosing what a new tab shows.** It's always the home page today (`new_tab` in
`workspace/tabs.rs`). Offer the same places as for the first tab.

**6. Other small conveniences.** The user left these open ("other qol customizations").
Ideas to show them, not decisions:

- Fonts for the interface and for code, and keyboard shortcuts, on the settings page. Both
  only work through the settings file today.
- Whether tabs come back after a restart
- Unified or split diffs as the default, tab width, wrapping long lines
- The merge method that's selected first
- Dates as "3 days ago" or in full
- What the pull request and issue lists show first
- The order of the repository's tabs, and hiding the ones never used

New settings go in `crates/settings/src/lib.rs`. A missing or wrong value falls back to
today's behavior, and the settings file's comments explain each one.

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

- A page that arrives while a change to it still waits to be sent shows the old state until
  the change is sent. Seen in the code (`fetch_page` in `crates/sync/src/pages.rs`), not yet
  in the app. Only the inbox puts waiting changes back.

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
