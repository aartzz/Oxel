# Next: finish Stage 1, then Stage 2

**The first slice is done** (23 December 2026): sign in, several accounts, the real inbox
from the local cache. Measured on the M2 Pro with 196 threads, release build:

| | Result | Target |
|---|---|---|
| Launch to the inbox on screen | 188 ms (median of 7) | 500 ms |
| Same, with no network at all | 189 ms | works offline |
| Memory after the first sync | 89 MB | 250 MB |
| CPU when idle | 0% | 0.5% |

The first launch of a new build takes about 800 ms, once, while macOS checks it.
Measure again with `tools/measure.py`.

## Still to do in Stage 1

- Command palette, settings file wired up, menu bar
- CI on all three systems, signed builds, automatic updates
- Text selection that survives scrolling
- Login tested against an organization that blocks Oxel

## Then Stage 2, in this order

1. Pull request page: conversation, files, commits, checks
2. Comments, reviews, merging, through the outbox
3. Issue page, lists with GitHub's search syntax
4. Inbox rules, Mac alerts, global hotkey

**Agreed with the user:** GPL-3.0-or-later. Commit locally and push to the private
`froziiik/Oxel` repository. With the user's real account, only read: no comments,
reviews, merges or marking as read. Test those against a fake server.

Update this file when something here is done.
