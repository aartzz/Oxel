# 05 Live updates

**Status:** not started · **Track:** A · **Size:** one session · **Needs:** 01

## Goal

A pull request that is open on screen changes when something happens on GitHub, within a second or two, without
asking GitHub all the time.

## Today

The open thread refreshes on a timer, faster while checks run. The inbox polls every 60 seconds. That is the fallback and
stays.

## What gh offers

`gh event listen --resource PULL_REQUEST_URL --event TYPES --follow` prints one JSON object per line, a CloudEvent with
`type`, `time` and `data`. The types cover: review submitted, comment created, the state changed, a new head commit, a merge
conflict, a check suite completed. Run `gh event listen --help` for the exact names of the installed version.

- It's a preview, for pull requests only, and only for accounts GitHub switched it on for.
- A subscription ends after 24 hours, and there's a limit on how many exist.
- `--timeout` ends it with status 8. Without `--follow` it stops after one event.

## Build

1. `crates/sync/src/live.rs`: `Engine::watch_live(account, repo, number)` returns a guard. While a guard exists, one gh
   process runs for that pull request, started 2 seconds after the page opened so that flicking through tabs starts none.
2. **Only the tab in front, and only while the window is visible.** At most three processes. The oldest goes first.
3. An event refreshes only what it's about: a comment the timeline, a check suite the checks, a new head the commits
   and files. Use the same wants with a `max_age` of zero, and at most one refresh of each kind in 2 seconds.
4. While it works, the timer slows down to 5 minutes. When the process ends, the timer goes back to normal.
5. Not switched on for this account: remember it for a week in the store setting `live_events:<account>`, and stay with
   the timer. No message, it's not the user's problem.
6. **Everything else gets a smarter timer:** an issue, a run, a project or a discussion in front refreshes every 30 seconds
   through conditional requests, which cost nothing when unchanged (304). Hidden tabs and a hidden window: never. On
   battery: half as often. Put the choice in one function with tests, not in every page.
7. New comments that arrive while the user reads don't move the page: show "2 new comments" at the bottom, as github.com does.

## Edge cases

- The Mac wakes up: end old processes, refresh what's in front once.
- Text the user is typing, a selection, an open menu and the scroll position survive every refresh. There are tests for the
  scroll position already. Add the rest.

## Done when

With the fake gh printing events, a comment made on the demo shows within 2 seconds, and the request count over a minute is
lower than with the timer. `tools/measure.py` still finds under 0.5% CPU when idle, with one live pull request open.
