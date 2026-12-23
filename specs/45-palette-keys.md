# 45 Palette, keys, hover cards

**Status:** not started · **Track:** A · **Size:** one session · **Needs:** nothing

## Goal

Everything can be reached from the keyboard, and pointing at things explains them.

## Today

`crates/app/src/palette.rs` (`actions()`, groups), `crates/app/src/keys.rs`. `PLAN.md` promises any repository, pull request, issue, branch, file or action, and GitHub's own keys.

## Build

1. **Palette:** first letters choose what's searched: `>` commands, `@` people, `#` issues and pull requests, `/` files, `:` line, `!` branches, `$` symbols (31), `?` help. Without one, everything. Results by how often and how lately they were used, letters in any order, the matching ones marked.
   Tab goes into a result: a repository, then its pages, files, branches.
2. **Every action of the page in front** is in it, with its keys: label, assign, close, merge, review, re-run. A page offers them through a new method `actions()` on `Page`, with an empty default.
3. **GitHub's keys:** `g c`, `g i`, `g p`, `g a`, `g b`, `g w`, `g g`, `g n`, `g d`, `t`, `w`, `l`, `b`, `y`, `s`, `/`, `c`, `x`, `r`, `q`, `m`, `a`, `e`, `j`, `k`, `o`, `u`, `.`. Compare with GitHub's page "Keyboard shortcuts". Sequences wait one second and never start in a text field.
4. **`?`** opens a sheet with the keys of this page, from the same table as the settings. Holding Cmd shows them on the buttons.
5. **Find in the page** (Cmd-F) everywhere: threads, diffs, logs, READMEs, files. One bar, one trait `Findable`, all matches marked, count, next, previous. It loads folded parts only when asked.
6. **Hover cards** after half a second: a person (`GET /users/{username}/hovercard` for the line that says why you know them), repository, issue, pull request, commit, team, label, milestone. From the cache at once, then fresh. With Follow and Star. They close when the pointer leaves, Esc, or by scrolling.
7. **Links in text:** Cmd-click opens in a new tab, Option-click copies. The menu has "Open in browser", "Copy link", "Copy as Markdown", "Copy `owner/repo#1`". The clipboard with a GitHub address offers to open it in the palette.
8. **Moving in lists** with `j`, `k`, arrows, Home, End, letters. The focus ring is always visible, and comes back to the same row after going back.
9. **Recent and closed:** Cmd-Shift-T opens the closed tab again, Ctrl-Tab goes by last use, a history page with search (from the store).

## Edge cases

- Keys on other keyboards: go by the letter, not by the place. `/` and `[` need Option or Shift on many.
- VoiceOver uses single keys: then sequences are off.
- A hover card must never cover what the pointer is on.

## Done when

A test goes through every action of the key table, and no two of the same page share keys. The palette answers within 16 ms with 5,000 entries. A whole review was done without a mouse on the demo.
