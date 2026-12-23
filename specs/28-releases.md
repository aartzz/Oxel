# 28 Releases

**Status:** not started · **Track:** B · **Size:** one session · **Needs:** 01 only for checking files

## Goal

Write, publish and change releases, upload files, and download them inside Oxel.

## Today

`crates/views/src/code/refs.rs` lists tags and releases. Files and zips open in the browser.

## What GitHub answers

- `POST /repos/{owner}/{repo}/releases`: `tag_name`, `target_commitish`, `name`, `body`, `draft`, `prerelease`, `make_latest`, `discussion_category_name`, `generate_release_notes`. `PATCH`, `DELETE /repos/{owner}/{repo}/releases/{release_id}`. If the tagged commit changes a
  workflow file, it needs the scope `workflow`: GitHub answers 404 without it.
- `POST /repos/{owner}/{repo}/releases/generate-notes`: `tag_name`, `target_commitish`, `previous_tag_name`. Answers with `name` and `body`.
- Files: `POST` to the release's `upload_url` at **`uploads.github.com`** with `?name=…&label=…`, raw bytes and `Content-Length`. `PATCH`, `DELETE /repos/{owner}/{repo}/releases/assets/{asset_id}`. Download:
  `GET` the same with `Accept: application/octet-stream`. At most 2 GB each, 1,000 files.
- `digest` of a file is its SHA-256. Locked releases: `immutable` on a release, `GET /repos/{owner}/{repo}/immutable-releases`.
- Checking where a file came from: `gh release verify-asset TAG FILE -R REPO --format json`, `gh attestation verify FILE -R REPO --format json`.
- Tags: `POST /repos/{owner}/{repo}/git/tags` and `/git/refs`, `DELETE /repos/{owner}/{repo}/git/refs/{ref}`.

## Build

1. **`Client::upload`** in `crates/github/src/http.rs`. `open` refuses to send the token to any other server, and it has to stay that way: allow exactly `https://uploads.github.com`, only for this function, and test
   that a lookalike host is refused. It streams the file and reports progress.
2. `Route::Release { repo, tag }` at `/releases/tag/{tag}`, `Route::EditRelease { repo, tag }` at `/releases/new` and `/releases/edit/{tag}`.
3. **The form:** tag with a picker (existing, or "Create v1.3.0 when published" with suggestions for the next numbers), target branch or commit, title, text in the editor, "Generate notes" since a chosen tag, files, pre-release, latest, discussion. Save draft or publish.
   Publishing asks once.
4. **Files:** drop them, with progress, cancel, try again and rename. Uploads run one after another and survive closing the tab, not the app: they start again then.
5. **Downloads in Oxel:** to the Downloads folder with progress in the header, "Show in Finder", and the checksum compared with `digest`. Every release and tag has its zip and tar. The app sets the quarantine mark, as a browser does, so that macOS still checks what's opened.
6. **"Verify"** on a file: with gh it says which workflow and commit built it. Without gh: the checksum only.
7. Compare two releases, edit, delete (with or without the tag), and reactions. A tag can be created and deleted on the tags page.
8. Watching only releases of a repository: spec 22.

## Edge cases

- Two files with the same name: GitHub refuses. Offer to replace the old one.
- A half-finished upload leaves a file with `state: "starter"`: delete it before trying again.
- A locked release can't be changed: hide the buttons and say why.

## Done when

The demo has its own upload address and checks the bytes. A 200 MB file uploads without growing memory by more than 20 MB. Tests cover publish, draft, notes, cancel, replace and the lookalike host.
