# 14 Changed files

**Status:** not started · **Track:** A · **Size:** two sessions, 1 to 6 first · **Needs:** nothing

## Goal

The "Files changed" tab is as good as github.com's, and works for pull requests too large for its API.

## Today

`crates/views/src/thread/files.rs` has the tree, unified and split, viewed marks, comments on lines, suggestions and a review draft. `crates/render/src/diff.rs`
makes the rows. `NEXT.md` says the menus above the files weren't compared. The files come from
`GET /repos/{owner}/{repo}/pulls/{pull_number}/files`: at most 3,000 files, and `patch` is missing for large ones.

## Build

**First session**

1. **The bar above the files** as on github.com: commits, file filter, conversations, viewed count, settings, "Review changes".
2. **Commits menu:** all, only new since my last review, one, or a range. Shift-click picks a range. One commit: `GET /repos/{owner}/{repo}/commits/{ref}`. A range and
   "since my review": `GET /repos/{owner}/{repo}/compare/{basehead}`, from the `commit_id` of the user's last review.
   Comments on a single commit keep their place in the whole diff only if the line is still there: otherwise they show under the file.
3. **Hide whitespace changes.** The API can't do it. With a clone: `git diff -w`. Without one: get both files as blobs, up to 1 MB each, and compare them
   here with the diff in `render`, ignoring whitespace. Line comments still use the real lines.
4. **Show more lines:** arrows between hunks, 20 at a time, or all. The new file's text comes from the clone, or from
   `GET /repos/{owner}/{repo}/contents/{path}` at the head. Lines added this way can't take comments on github.com's side, so the plus isn't there.
5. **File filter:** by type, by name, only mine as code owner, hide viewed, hide deleted. Files that a `.gitattributes` calls `linguist-generated`,
   lock files and vendored folders start closed, with "Load diff".
6. **Tree:** folders with one child in one row, marks for added, removed, renamed, number of comments. `[` and `]` go to the next file, `n` and `p` to the
   next conversation.

**Second session**

7. **Code owners:** a shield with the names on each file. Parse `CODEOWNERS` from the base branch (`.github/`, root, `docs/`), last match wins. Pure function with
   tests. Errors in it from `GET /repos/{owner}/{repo}/codeowners/errors`.
8. **Images** side by side, with a slider, and laid over each other. The same for SVG, with "Show source". Sizes and bytes below.
9. **Rich diff** for Markdown: rendered, with added and removed blocks marked. **Notebooks**: cell by cell. **CSV**: as a table with marked cells.
   Needs the shared parts of spec 30, or brings them.
10. **Large pull requests** from local git. With a clone: fetch `refs/pull/N/head` and the base, and diff the merge base. Without one, and when files are cut off:
    offer "Load all files with git", which makes a small clone without file contents (`--filter=blob:none --bare`) in `OXEL_HOME/clones`, limited to 2 GB in all, the oldest
    deleted first. This is what `PLAN.md` promised.
11. **Mark checks on lines:** annotations of check runs (`GET /repos/{owner}/{repo}/check-runs/{check_run_id}/annotations`) and code scanning alerts of this pull request, as
    boxes under the line, which can be hidden.
12. **Dependency review:** for changed lock files, what was added, removed or raised, with license and known holes (`GET /repos/{owner}/{repo}/dependency-graph/compare/{basehead}`).
13. Moved lines get their own quiet color. Function names in the hunk's head. Line comments on a whole file (`subject_type: "file"`).

## Edge cases

- A force push while reading: a bar "New changes" with "Refresh". Comments written so far stay with their commit.
- Submodules show both commits with a link to compare. LFS files say so. Only the mode changed: say that.

## Done when

The demo has a pull request with 3,100 files, one with an image, a notebook, a generated file and code owners. A 50,000-line diff
still scrolls without dropped frames (`tools/measure.py`, and by eye).
