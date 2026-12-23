# 29 Code pages

**Status:** not started · **Track:** B · **Size:** one session · **Needs:** nothing

## Goal

The small things github.com has around files, folders, branches and the About box.

## Today

`crates/views/src/code/` has the repository page, files, blame, history, branches, tags, compare and code search.

## Build

1. **File page:** copy the path, copy the lines, copy a link to this exact version (`y`), raw, download, open the same file on another branch, `l` to jump to a line, history and blame as buttons, contributors to the file. Wrap long lines. Lines longer than 2,000 characters can be opened.
2. **Links into code:** shift-click for a range, a menu at the line numbers: copy link, copy lines, open in blame, new issue with these lines, ask Copilot (04). A link pasted in a comment shows the lines, as GitHub's HTML has them.
3. **Blame:** who and when by color of age, "Blame before this change" on each block, and ignored commits of `.git-blame-ignore-revs`. GraphQL's `blame(path:)` is there already.
4. **Folder page:** the last commit for each entry (GraphQL `history(first: 1, path:)` in one query with aliases, 40 at a time), README of a folder, symlinks and submodules with their target. "Go to file" (`t`) finds by letters in any order.
5. **Repository page:** README, Code of conduct, License, Security as tabs, contents of a README, "Contributors" and "Languages" with links, "Used by" isn't in the API. A license with its summary from `GET /licenses/{license}`. Empty and archived repositories have their notes. Unusual
   files at the top are folded after 100.
6. **About:** edit description, link and topics (`PUT /repos/{owner}/{repo}/topics`, with suggestions from `/search/topics`), and choose what's shown. Social picture in the tab's preview.
7. **Branches:** new from any commit or branch, rename (`POST /repos/{owner}/{repo}/branches/{branch}/rename`), delete, restore, default marked, how far ahead and behind, its pull request, protected or not. Yours, active, stale, all.
8. **Compare:** across forks, pickers on both sides, two or three dots, start a pull request.
9. **Commits:** filter by person, by date, by path, checks beside each, "Verified" with details, copy the id, browse the files at that commit. GraphQL `history(author:, since:, until:, path:)`.
10. **Star, Watch, Fork numbers** open lists: `GET /repos/{owner}/{repo}/stargazers`, `/subscribers`. Forks: spec 27.
    **"Cite this repository"** when there's a `CITATION.cff`: APA and BibTeX to copy.
11. **Download** the repository as a zip: `GET /repos/{owner}/{repo}/zipball/{ref}`, through the download part of spec 28.

## Edge cases

- Folders with more than 1,000 entries: REST's `contents` stops there. Use `GET /repos/{owner}/{repo}/git/trees/{tree_sha}`.
- Branches with `/` in the name: an address such as `/tree/a/b/c` can be read in several ways. `from_url` already leaves that to the page: keep it so, and test it.
- Renaming the default branch: the clone's own branch has to follow. Offer it.

## Done when

Each point is checked against github.com in Chromium with `cli/cli` or a similar repository, and changes have tests on the demo.
