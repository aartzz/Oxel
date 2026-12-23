# 40 Remotes, submodules, LFS, worktrees

**Status:** not started · **Track:** B · **Size:** one session · **Needs:** nothing

## Goal

The parts of a clone that still need the terminal.

## Today

`crates/git` has `remotes`, `fetch`, `pull`, `push`, `set_upstream`, `checkout_pull`, worktrees. Pages are in `crates/views/src/local/`. Writes go through the installed `git` (`run.rs`), after a snapshot (`undo.rs`).

## Build

1. **Remotes:** list with fetch and push address, add, rename, change, remove, prune. "Add the upstream" for a fork. Fetch all. https to ssh and back.
2. **Fetching in the background** every ten minutes for clones that are open, not on battery below 50%, never when it needs a password (`GIT_TERMINAL_PROMPT=0`). Ahead and behind on every branch. Setting `git.fetch_every`.
3. **Submodules:** a list with the wanted and the present commit, changed or not. Init, update, update to the newest, sync, add, remove. After switching branches, offer to update. Commit pointers show as "from a1b2c3 to d4e5f6, 12 commits", which opens the comparison.
4. **LFS:** which patterns, files with size, fetched or not, `lfs pull`, `prune`, track a pattern from a file's menu. Locks: list, lock, unlock. If `git-lfs` isn't installed: say so when a repository uses it. Warn before a commit with a file over 50 MB, and offer LFS. Over 100 MB GitHub refuses.
5. **Worktrees:** a page with all of them, their branch, changes, size. New from a branch, a pull request (`checkout_pull` into a new folder, without touching the present one) or an issue (12). Remove asks if something isn't committed. Prune. Lock.
6. **Partial and shallow clones:** in the clone form: without history, without file contents, only some folders (`sparse-checkout`). For a clone that's there: get the full history, change the folders.
7. **Repository settings on this Mac:** name and email, default branch for new ones, pull with merge or rebase, hooks (list, on, off, edit), ignored files. **Ignore** from a file's menu: this file, this ending, this folder, or only here (`.git/info/exclude`).
8. **Clean:** untracked files in a list with ticks, to the Trash and not deleted.
9. **Maintenance:** size, `git gc`, `git maintenance`, unreachable commits.
10. **Turn a folder into a repository,** remove a clone from the list, or move it to the Trash (asks, names what isn't pushed).

## Edge cases

- Submodules can point at any address: ask before fetching from another server than the parent's. Keep git's own `protocol.file.allow` default.
- Hooks are programs. Never switch one on by itself.
- Commands that take long show git's own progress and can be stopped.

## Done when

`crates/git/tests/integration.rs` covers each function with generated repositories, undo included. LFS tests are skipped without `git-lfs`.
