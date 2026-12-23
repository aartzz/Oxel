# 42 Committing

**Status:** not started · **Track:** B · **Size:** one session · **Needs:** nothing

## Goal

The page for changes and commits handles everything git can do there.

## Today

`crates/views/src/local/changes.rs` stages by file, hunk and line, commits, amends and stashes.

## Build

1. **Message:** a mark at 50 and 72 characters, template of `commit.template`, last messages, "Conventional commits" as an option with type and scope, `#` and `@` completions, emoji. Issue numbers from the branch's name are offered.
2. **People:** co-authors by picker (`Co-authored-by:`), sign off (`-s`), another author, another date. For this Mac's clones: which name and email are used, with a warning if the email isn't one of the account's, so that commits don't count.
   This is for the app's users. Oxel's own commits never name Claude.
3. **Signing:** state, method (GPG, SSH), key. "Set up signing with an SSH key" in three steps, up to adding it to GitHub (23). Show why signing failed. "Verified" for local commits.
4. **Hooks:** their output while they run, stop them, "Commit without hooks" for one commit, never as a lasting choice.
5. **Stage better:** by word, edit the staged version itself, split a hunk, only whitespace, discard with undo, mark as "intent to add", assume unchanged, and the same view for two versions of a picture.
6. **Changelists:** groups of changes for several commits, kept on this Mac. Commit them one by one.
7. **Before the commit:** checks that warn: conflict marks, secrets by GitHub's public patterns, files over 50 MB, `.env`, `TODO` in added lines (off), wrong line ends. Each can be switched off.
8. **After it:** push at once, open a pull request, or go to the next changelist. "Undo commit" as today.
9. **Stashes:** by file and by line, name, show, apply only some files, turn into a branch, drag onto a branch.
10. **Draft of the message on this Mac,** by clone and branch.
11. **Fix from the page:** edit small things in the diff, saved to the file.
12. **Write the message with a command:** a setting `git.message_command`, whose output goes in the field. The staged diff goes to its stdin. Empty from the start, and Oxel ships no such command, so nothing leaves the Mac unless the user sets it up.

## Edge cases

- Files that change while the page is open: line numbers are checked again before staging. `watch` tells.
- Line ends, missing last line, binary files, renames with changes, `chmod`: each has a test for staging by line.

## Done when

Integration tests for each kind of commit, hook and signature (with a key made in the test). Staging by word is compared with `git add -p` with `e`.
