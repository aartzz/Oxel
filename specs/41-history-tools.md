# 41 History tools

**Status:** not started · **Track:** B · **Size:** one session · **Needs:** nothing

## Goal

Find a change, get lost work back, and take changes along.

## Today

`crates/git` has `log`, `graph`, `blame`, `diff_range`, `rebase_plan`, `undo_log`. A bisect in progress is only recognized. The pages: `history.rs`, `rebase.rs`, `conflicts.rs`, `refs.rs` in `crates/views/src/local/`.

## Build

1. **Search the history:** words in messages, person, dates, path, and in the changes themselves (`-S`, `-G`). In the background, results as they come.
2. **History and blame of a file or of lines,** from the working copy, renames followed (`--follow`, `-L`). The same pages as online, with a switch between both.
3. **Bisect:** start from two commits or "It worked last week". A bar with Good, Bad, Skip and how many are left. A command to run by itself (`git bisect run`), with its output. It ends with the commit, and with the branch as it was before.
4. **Reflog as "Recent positions":** where each branch was, in words ("before the rebase"), with "Go back" and "New branch here". Lost commits: `git fsck --lost-found`, with their files. Closed stashes too.
5. **Compare** any two of: commit, branch, tag, working copy, stash. By dragging one onto the other or choosing both.
6. **Patches:** copy as a patch, save (`format-patch`), apply from a file, the clipboard or a pull request's `.patch` address (`git am`, or as changes), with conflicts in the resolver.
7. **Change the past:** edit the message of any commit, split one, move files between two commits, squash chosen ones, change author or date, drop. All of it through `run_rebase` with `--update-refs`. A warning when it was pushed already.
8. **Fixup:** "Add to that commit" for staged changes, and "Find the right commit" by blame of the changed lines, as `git absorb` does.
9. **Notes and tags:** show notes, make signed and plain tags, push and delete them.
10. **Graph:** hide branches, only the first parent, collapse merged ones, mark my commits, drag a branch onto another (merge, rebase, asks), avatars, which commits are pushed.
11. **Rerere:** offer to remember conflict solutions, list and forget them.

## Edge cases

- Bisect with changes in the working copy: stash them first, and bring them back.
- Every command that moves a branch takes a snapshot first. Test that "Undo" works after each one.
- 500,000 commits: the search stops with the page, and memory stays flat.

## Done when

Tests with generated repositories for each. Bisect finds a planted commit among 100. A history of the size of the Linux kernel opens within a second.
