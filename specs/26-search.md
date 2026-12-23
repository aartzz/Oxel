# 26 Search

**Status:** not started · **Track:** A · **Size:** one session · **Needs:** nothing

## Goal

One search page for everything on GitHub, with the numbers for each kind at the side, as on `github.com/search`.

## Today

Three separate pages: issues and pull requests (`search.rs`), code (`code/code_search.rs`), and the palette. Repositories, people, commits, topics and discussions can't be searched.

## What GitHub answers

- REST: `GET /search/repositories`, `/search/users`, `/search/commits`, `/search/topics`, `/search/issues`, `/search/code`, `/search/labels`. With `Accept: application/vnd.github.text-match+json` they say where the words were found.
- GraphQL `search(type:)`: `REPOSITORY`, `USER`, `DISCUSSION`, `ISSUE_ADVANCED`, each with a count. Marketplace, packages and wikis can't be searched.
- 30 searches a minute, code 10 a minute. At most 1,000 results.

## Build

1. `Route::Search { kind, query, sort }` at `/search?q=…&type=…`. `from_url` keeps sending a search in one repository to where it goes today. Code and issues use their pages' lists inside this one.
2. The sidebar with all kinds and counts. The counts come from one GraphQL query plus one request each for commits and code. Ask for those two only when the user stops typing for a second.
3. Rows as on github.com: repositories with language, stars, topics, last change and a star button, people with bio and Follow, commits with the message and "Browse", topics, discussions.
4. **Filters** at the side by kind: language, stars, size, license, archived, forks, dates. They change words in the search, like `terms.rs` does for lists.
5. **Completions** in the field: qualifiers with their values, earlier searches, saved ones. A help box with the qualifiers.
6. The search button in the header and `/` open this field. Enter with a plain word goes to all repositories, or first to the current one, as github.com does.
7. Saved searches work for every kind (18).
8. **On this Mac first:** results from the cache show at once, above those from GitHub (44 makes that a full-text search).

## Edge cases

- `incomplete_results: true`: say that GitHub stopped early.
- Limit reached: "Again in 23 seconds", and it goes on by itself once.
- Words with `:` and quotes go through `terms.rs`. Private repositories never go to another service.

## Done when

The demo answers every kind. Addresses from github.com with `type=repositories`, `users`, `commits`, `topics`, `discussions`, `code`, `issues` and `pullrequests` open the right one.
