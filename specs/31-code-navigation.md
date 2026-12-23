# 31 Finding your way in code

**Status:** not started · **Track:** B · **Size:** one to two sessions · **Needs:** nothing

## Goal

Symbols, jump to definition, find uses, and an instant search in repositories you have, without GitHub's limit of ten searches a minute.

## Today

Highlighting uses tree-sitter grammars (`crates/ui/src/highlight.rs`), which make up half the program's size. `code_search.rs` asks GitHub. `PLAN.md` promised instant local search in cloned repositories.

## Build

1. **Local search** in a clone, on any branch: read blobs with `gix` or `git grep`, in parallel, with results after the first 50 ms. Words, whole words, upper and lower case, regular expressions, path and language filters, context lines. It searches the working copy, or a chosen ref.
   The page is the one that's there. A switch says "This Mac" or "GitHub", on this Mac from the start if there's a clone.
2. **Replace in files** for the working copy: a preview by file with ticks, then written as uncommitted changes. A snapshot comes first (`crates/git/src/undo.rs`).
3. **Symbols of a file** on the right, as on github.com: functions, types, headings of Markdown. From tree-sitter queries (`tags.scm` of each grammar, credit them). A field finds in it. The current one is marked while scrolling, and the names stay at the top of long blocks.
4. **Definitions and uses:** a click on a name shows where it's defined and used, by name, not by meaning, and the page says so. In a clone from an index, without one only in this file plus GitHub's code search.
5. **The index:** one file for each clone in `OXEL_HOME/index/`, made in the background with low priority, only for repositories that were opened in the last month, refreshed by changed blobs. At most 200 MB for all. Off on battery below 50%.
6. **"Go to symbol"** in the palette with `$`: in this file first, then in the repository. `@` and `#` belong to people and issues (45).
7. **Search across all clones** from the palette and the search page.

## Edge cases

- Huge repositories: stop after 10,000 results and say so. Skip binary files and those over 5 MB.
- Languages without queries: no symbols, no message.
- The index must not slow anything down: measure idle CPU afterwards.

## Done when

A word in a clone of a repository with 50,000 files shows its first results within 200 ms. Symbols are right in 20 files of 10 languages, compared with github.com. Notes on the size of the program before and after.
