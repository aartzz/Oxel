# 25 Home and Explore

**Status:** not started · **Track:** A · **Size:** one session · **Needs:** nothing

## Goal

The home page shows what happened around you, and there's a page to find new repositories. `PLAN.md` said "little or no API". For the feed there is one, though it's late by up to six hours.

## Today

`crates/views/src/home.rs`: repositories, what waits for you, recent pages.

## What GitHub answers

- `GET /users/{username}/received_events` (at most 300 events, 90 days) and `/users/{username}/events/orgs/{org}`. An answer says in `X-Poll-Interval` how often to ask.
  Kinds: `WatchEvent` (a star), `ForkEvent`, `CreateEvent`, `ReleaseEvent`, `PublicEvent`, `PullRequestEvent`, `IssuesEvent`, `PushEvent`, `MemberEvent`, `DiscussionEvent`, and more.
- Topics: `GET /search/topics`, GraphQL `topic(name:) { relatedTopics stargazerCount repositories }`, mutation `updateTopics` for a repository.
- **Trending has no API.** Close to it: `GET /search/repositories?q=created:>DATE&sort=stars`, also by language. Descriptions of topics and collections are files in the public repository `github/explore`.
- Suggestions for you: no API.

## Build

1. **Feed** on the home page, between what waits and the recent pages: grouped as on github.com ("mona and 3 others starred acme/rocket"), with the repository as a card and a star button. Filters: stars, releases, new repositories, people,
   organizations. The page says how old the newest one is.
2. **Arrange the home page:** each section can be hidden and moved. Settings `home.sections`. New sections to choose: failed runs of my repositories, my pull requests that can be merged, mentions, due milestones, pinned repositories, agents (04), my
   review queue (15).
3. **Several accounts:** sections show all, with the account's picture, or one chosen above.
4. `Route::Explore` at `/explore`, `Route::Topic(name)` at `/topics/{name}`, `Route::Trending { language, since }` at `/trending`. "Trending" is named "New and popular", and a line says how it's found.
5. A repository's topics are links here. Editing them is part of the About box in spec 29.
6. **Changelog** of GitHub: its feed at `https://github.blog/changelog/feed/` as an optional section, off from the start, because it asks another server.

## Edge cases

- Events are old and can repeat: use their `id`, and never alert because of them.
- A search for repositories counts against 30 searches a minute, so save answers for an hour.

## Done when

The demo answers with 40 events of 10 kinds and they read like GitHub's sentences. Hiding every section leaves a page that still makes sense. The home page still opens within 50 ms from the cache.
