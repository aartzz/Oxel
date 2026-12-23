# 20 Gists

**Status:** not started · **Track:** A · **Size:** one session · **Needs:** nothing, the scope `gist` is asked for

## Goal

See, search, write and share gists.

## What GitHub answers

- `GET /gists`, `/gists/public`, `/gists/starred`, `GET /users/{username}/gists`, `GET /gists/{gist_id}`, `GET /gists/{gist_id}/{sha}`.
- `POST /gists` (`description`, `public`, `files: { "name": { content } }`), `PATCH /gists/{gist_id}` (a file set to `null` is deleted, `filename` renames), `DELETE`.
- `/gists/{gist_id}/comments`, `/commits`, `/forks`, `PUT`, `DELETE`, `GET /gists/{gist_id}/star`.
- Files over 1 MB are cut (`truncated`): read `raw_url`. That's `gist.githubusercontent.com`, so without the token. Over 10 MB only by cloning.
- Secret or public is chosen once. `PATCH` can't change it, so the form says that.
- The HTML of a Markdown file comes from `POST /markdown`.

## Build

1. Types `crates/github/src/gists.rs`, wants and `Action::Gist(GistChange)`, demo with 6 gists.
2. **`Route::Gists { login, tab }`** and **`Route::Gist { owner, id, sha }`**, with addresses on `gist.github.com`: `from_url` has to take that host too. Side menu "Gists", and "Gists" on a profile.
3. **The list:** mine, starred, all public ones, by language and words. GitHub can't search gists, so the search covers the loaded ones, and the page says so. A row shows the first ten lines, like
   github.com.
4. **One gist:** each file with highlighting, line numbers, raw, copy, and Markdown rendered. Tabs: Code, Revisions (drawn by `views::patch`), Stargazers by number, Forks. Comments below, with the usual field and reactions left out:
   gists have none.
5. **Writing:** several files, names with a language found by the ending, description, secret or public. Drop files in. Drafts are kept.
6. Star, fork, delete, clone (opens the clone form with the gist's git address), copy the embed code.
7. **From anywhere:** "Create gist" for selected lines in a file, a log, a diff, and in the palette for the clipboard.

## Edge cases

- "Secret" isn't private: anyone with the link can read it. The form says that in one line.
- An empty file isn't allowed. A gist without files is deleted by GitHub: ask before removing the last one.
- Binary files show their size and "Download".

## Done when

Tests for create, change, rename, delete a file, star, fork and comment. A gist with 20 files scrolls smoothly.
