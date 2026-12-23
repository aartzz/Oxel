# 11 Writing

**Status:** not started · **Track:** A · **Size:** one session · **Needs:** nothing

## Goal

The comment field does what github.com's does: preview, saved replies, slash commands, and it never loses a word.

## Today

`crates/views/src/editor.rs` (`MarkdownEditor`) has the toolbar and completions for `@`, `#` and emoji. It has no preview. `apply_format`,
`detect_trigger` and `apply_completion` are pure functions with tests. Add to them.

## What GitHub answers

- `POST /markdown` with `text`, `mode: "gfm"`, `context: "owner/name"` returns the HTML GitHub would show.
- `viewer { savedReplies(first: 100) { nodes { id title body } } }`. They can only be read.
- Templates: `issueTemplates`, `pullRequestTemplates`. They're used in `create.rs` already.

## Build

1. **Write and Preview** tabs. `POST /markdown` is a request that changes nothing, so it's a new kind of want with a body,
   `Want::Post { path, body }`, saved by a hash of both and forgotten after a day. Allowed with `OXEL_READ_ONLY`.
   Offline, or after a second without an answer: a simple preview from a Rust Markdown parser (`pulldown-cmark`), marked "Simple preview".
2. **Saved replies:** a menu in the toolbar and `/reply`. Search by title. "Manage on github.com" at the bottom. Replies of
   Oxel's own can be added in the settings file under `replies`, with the placeholders `{author}`, `{number}`, `{repo}`.
3. **Slash commands** at the start of a line: `/table` asks for rows and columns, `/details`, `/tasklist`, `/code` with a language, `/alert`,
   `/reply`, `/template`, `/duplicate` (issue picker, writes "Duplicate of #n").
4. **Lists go on:** Return continues a list, a quote or a numbered list, twice ends it. Tab and Shift-Tab move the level. Pasting a link on
   selected words makes a link. Pasting cells from a spreadsheet makes a table. Pasting HTML keeps the plain text, and
   Cmd-Shift-V always does.
5. **Completions:** `#` finds issues, pull requests and discussions by number and by words, also `owner/repo#`. `@` lists the people in the
   thread first, then teams. A commit id or a GitHub link in the text shows as a chip in the preview, as on github.com.
6. **Drafts** for every field: comments, reviews, replies, new issues and pull requests, edits, discussions. Saved a second after typing stops, by
   account and place, in the store setting `draft:<place>`. The page "Drafts" in the side menu lists them, with "Open" and "Delete". A thread with one
   shows "Draft" in the list.
7. **Large field:** the button in the corner opens the text in the whole tab, with write and preview side by side.
8. **Your editor:** Cmd-Shift-E opens the text in `$EDITOR` or the editor from the settings, and takes it back when the file is saved.
9. **Spelling** from macOS (`NSSpellChecker`) with underlines and suggestions in the menu, if gpui-kit's field allows drawing them. An hour at most.

## Edge cases

- The user switches to Preview and back: the cursor and the selection are where they were.
- A draft for a comment that was deleted, or a thread that was locked: keep the text and say why it can't be sent.
- Return while a completion is open picks it and doesn't continue the list.

## Done when

Each new function has tests. On the demo: write in five places, quit with Cmd-Q, start again, and all five texts are there.
