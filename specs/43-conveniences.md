# 43 Small conveniences

**Status:** not started · **Track:** A · **Size:** one session · **Needs:** nothing

## Goal

The rest of customization. The user was asked on 23 December 2026 which of these they want, and then said to build everything that's planned. So build all of them, each with **today's behavior as the default**.

## Today

`crates/settings/src/lib.rs` has the settings, `crates/views/src/settings_page.rs` and `settings_page/` the page. A missing or wrong value falls back to the default.

## Build

| Setting | Values | Default |
|---|---|---|
| `font.ui`, `font.size` on the page | A dropdown with a preview, only installed ones | as today |
| `font.code`, `font.code_size` on the page, new: `font.ligatures` | also | as today |
| Shortcuts on the page | List with search, press the new keys, conflicts shown, reset one or all. Writes `keys` in the file | as today |
| `tabs.restore` | all, pinned only, none | all, as today: `save` in `crates/app/src/workspace.rs` |
| `diff.view` | unified, split, by width | unified |
| `diff.tab_width` | 2, 4, 8, by `.editorconfig` | 8 |
| `diff.wrap`, `diff.whitespace`, `diff.context` | on or off, hide or show, lines | off, show, 3 |
| `merge.method` | last used here, merge, squash, rebase | last used here (16), at first what GitHub allows |
| `merge.delete_branch` | ask, always, never | as today |
| `dates` | "3 days ago", full, both on pointing | "3 days ago" |
| `lists.pulls`, `lists.issues` | the search a list starts with | `is:open` |
| `repo.tabs` | order by dragging, hidden ones go to "More" | GitHub's order |
| `images` | load by themselves, on a click, never for private repositories | by themselves |
| `motion` | as macOS, reduced | as macOS |
| `sidebar.width`, `scrollbars`, `zoom` | | as today |

Also:

1. **Own themes:** a file in `themes/` beside the settings file, in the shape of `SCHEMES` in `crates/ui/src/theme/schemes.rs`, read again when it changes. "Copy this theme" makes one from any. Import VS Code themes. Colors that can't be read get a warning, with the test that's there.
2. **Accounts:** a color and a short name for each, shown on tabs, which account opens which organization by itself (`accounts.owners`), and which one is used for links.
3. **Search in the settings,** "Changed ones only", reset one, open the file, export and import without anything private. An import never brings
   `git.message_command`, `git.editor` or `gh.path`: those start programs.
4. **By repository:** `repos."owner/name"` can override diff, merge and list settings.

## Edge cases

- The file is the user's: writing keeps their comments and order. `file.rs` does that already. Test every new kind of value.
- A font that's gone, a wrong shortcut, two actions with the same keys: the page says so, and the app starts.
- Changing the font size keeps the scroll position.

## Done when

Each setting has a test for its default and for a wrong value. The page was looked at in all sizes. `TEMPLATE` explains each in one line.
