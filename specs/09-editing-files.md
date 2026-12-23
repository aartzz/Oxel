# 09 Editing files

**Status:** built, 23 December 2026. Everything in "Done when" was tried on the demo GitHub, and the fork that is made first.
Left out: workflow files through `gh` before the new sign-in (needs spec 01, the commit box offers the sign-in instead), and merging
both sides of a conflict by hand. Never tried: dropping files with the mouse (a script can't; `OXEL_DROP` hands them over instead),
the file dialog, "Open in editor" in the new menu, Windows line ends in the app, and anything on the real GitHub · **Track:** B · **Size:** one session ·
**Needs:** nothing, 01 only for workflow files before the new sign-in

## Goal

Create, change, move and delete files in a repository without a clone, and end with a commit or a pull request.

## Today

`crates/views/src/code/file.rs` shows files. Only suggestions make commits through the API: see `Suggest` in
`crates/sync/src/action.rs`. `crates/views/src/create.rs` opens a pull request from a range.

## What GitHub answers

- Mutation: `createCommitOnBranch` with `branch { repositoryNameWithOwner, branchName }`, `message { headline, body }`, `expectedHeadOid` and
  `fileChanges { additions { path, contents }, deletions { path } }`. Contents are base64. Several files in one commit, signed by
  GitHub. A move is a deletion and an addition. If the branch moved on, it fails, so nothing is overwritten.
- A new branch: `POST /repos/{owner}/{repo}/git/refs`. A fork: `POST /repos/{owner}/{repo}/forks`.
- It can't set the executable bit, and it drops it from a file it changes. For those, use blobs, trees and commits
  (`POST /repos/{owner}/{repo}/git/blobs`, `/git/trees`, `/git/commits`, `PATCH /repos/{owner}/{repo}/git/refs/{ref}`).
- Files in `.github/workflows` need the scope `workflow`. Add it to `SCOPES` with this spec. Until the user signs in
  again, `gh api` can do it, since its login has that scope.

## Build

1. `Route::EditFile { repo, rev, path }` and `Route::NewFile { repo, rev, folder }`, with the addresses `/edit/…` and `/new/…`. Also `/delete/…` and
   `/upload/…`.
2. The editor: gpui-kit's code editor with our colors, line numbers, find and replace, the file's own indentation, tabs or spaces
   and line ends. Tabs above it: Edit, and Changes with a diff from `render`. Markdown files get Preview through
   `POST /markdown` with `context` set to the repository.
3. The path is a field, as on github.com: typing `/` makes a folder. Changing it moves the file.
4. "Commit changes…" opens a box: message, longer text, "to `main`" or "to a new branch and open a pull request". The second one is
   chosen if the branch is protected (`GET /repos/{owner}/{repo}/rules/branches/{branch}`) or the user can't push. It ends on the new pull request form.
5. No right to push: "You need a fork to propose changes", which forks and commits there.
6. **Uploading:** drop files or folders on the file list. A list of what's coming, then the same box. Up to 25 MB for each file.
7. **Deleting** a file or a folder, with the same box.
8. Unsaved text is a draft in the store, by account, repository, branch and path. It comes back after a restart. Closing the tab asks.
9. "Edit" in the menu of a file in a pull request opens its branch. Files larger than 1 MB can't be edited here.
10. If a clone exists, "Open in editor" stays the first choice in the menu.

## Changes

`Action::Commit { repo, branch, base, message, files, new_branch, fork }`. Not `repeatable`: after an uncertain answer, read the branch's head
and compare the message and the tree. Patch the saved file and folder, and drop the saved pages of that branch.

## Edge cases

- The branch moved on: show what changed in this file, with "Use my version", "Use theirs" and both side by side.
- Files with a different encoding than UTF-8, or with binary parts: read-only. LFS pointers: say so, don't edit.
- A final line break stays as it was, unless the user changes it.

## Done when

On the demo: edit, move, delete, create in a new folder, upload two files, each once to the branch and once as a pull request, and one
conflict. An executable script keeps its bit.
