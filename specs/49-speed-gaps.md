# 49 Speed and known gaps

**Status:** not started · **Track:** B · **Size:** one session, and again before each release · **Needs:** nothing

## Goal

The numbers of `PLAN.md` hold with everything built, and "Never tried" in `NEXT.md` gets shorter.

## Build

1. **Measure** with `tools/measure.py --demo --check` and the real inbox, reading only. Alone, on a release build, plugged in: on battery the numbers don't count. Write them in the table of `NEXT.md`.
2. **More of them in CI:** a 50,000-line diff, a 1,000-comment thread, a 100,000-line log, ten windows, a night of running (memory after 1,000 page changes with the demo). Frame times from GPUI, not by eye.
3. **Size of the program:** 108 MB, half of it grammars. Compare: grammars compiled with `opt-level = "s"`, only 40 common ones built in and the rest loaded when needed from the app's folder, compressed tables. Under 70 MB is the goal, without a slower start.
4. **Idle:** nothing wakes up when the window is hidden. Look with `powermetrics` and Instruments for a minute. `PLAN.md` wants under 0.5%.
5. **Build time and disk:** debug builds take 9 GB. Look at `split-debuginfo`, `debug = false` for tests, one test program for each crate instead of many, `cargo build --timings`. Every GB counts here.
6. **Never tried,** as far as it goes without changing anything on GitHub: the global shortcut with another app in front, clicking a Mac alert, cloning through the form, opening an editor, the rebase and conflict pages since the sizes changed, code search, a large real project, lists of a large repository.
7. **Known gaps:** everything under that heading in `NEXT.md`.
8. **Robustness:** odd answers. Take the saved answers of the demo and leave out each field once, or make it `null`: no page may crash. Fuzz `html.rs`, `diff.rs`, `log.rs`, `terms.rs` for a minute each with `cargo fuzz` or `proptest`.
9. **When it does crash:** a report in `OXEL_HOME/crashes`, without names or tokens, and next time "Open an issue with it" after showing its text. Nothing is sent by itself.
10. **Log file** with a size limit, a page "Diagnostics" with versions, limits (`GET /rate_limit`), sizes and "Copy". Tokens can't get in: a test for the type that holds them.

## Done when

`NEXT.md` has new numbers, all under the targets, or a line with the reason. "Never tried" names only what needs the user or a change on GitHub.
