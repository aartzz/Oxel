# 33 Insights

**Status:** not started · **Track:** B · **Size:** one session · **Needs:** nothing

## Goal

The tab "Insights" of a repository, drawn natively.

## What GitHub answers

| Page | Request |
|---|---|
| Pulse | GraphQL counts through `search` for merged, opened, closed in the period, plus releases and the commits of `history(since:)` |
| Contributors | `GET /repos/{owner}/{repo}/stats/contributors`: weeks with additions, deletions, commits, for the 100 most active |
| Commits | `/stats/commit_activity` (a year by week and day), `/stats/punch_card` |
| Code frequency | `/stats/code_frequency`: only under 10,000 commits |
| Traffic | `/traffic/views`, `/traffic/clones`, `/traffic/popular/paths`, `/traffic/popular/referrers`: 14 days, only with push access |
| Stars over time | `GET /repos/{owner}/{repo}/stargazers` with `Accept: application/vnd.github.star+json` has dates |
| Forks | The page of spec 27 |
| Dependencies | `GET /repos/{owner}/{repo}/dependency-graph/sbom/generate-report`, then `/sbom/fetch-report/{sbom_uuid}`. The direct `/sbom` was closed in November 2026. Changes: `/dependency-graph/compare/{basehead}` |
| Community | `GET /repos/{owner}/{repo}/community/profile` |
| Actions usage | From the runs: time and failures by workflow, counted here |

**`/stats/…` answers 202 while GitHub counts.** Ask again after 3, 10 and 30 seconds, then say it takes longer.

## Build

1. `Route::Insights { repo, page, period }` at `/pulse`, `/graphs/contributors`, `/graphs/commit-activity`, `/graphs/code-frequency`, `/graphs/traffic`, `/network/dependencies`, `/community`. The tab "Insights" has its pages at the left.
2. **Charts** in `crates/ui/src/chart.rs`: lines, bars, stacked areas, a heat map. Drawn with GPUI paths, with an axis, hovering, and keys to move through points. Colors from `cx.palette()`, checked for contrast in all themes. Each chart can be read as a table, which also helps VoiceOver.
3. **Traffic is only kept for 14 days by GitHub.** For repositories the user pins, Oxel saves the daily numbers each day in the store, so that a longer history grows on this Mac. Say so on the page. A setting turns it on.
4. **Actions performance:** average and slowest time, failure rate, flaky jobs (failed, then fine on the same commit), by week.
5. Dependencies as a list with version, license, how it's used, and alerts (34). Export as SPDX.
6. Contributors with a time range to drag over. A click filters the commits.

## Edge cases

- A repository without commits, a new one without numbers, archived ones.
- No push access: the traffic page explains it.

## Done when

All pages work with the demo's made-up numbers, with a 202 first. Charts were looked at in light, dark, and high contrast.
