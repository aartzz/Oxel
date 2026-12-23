# 44 Offline and full-text search

**Status:** not started · **Track:** B · **Size:** one to two sessions · **Needs:** nothing. **The only spec before 52 that changes the database**

## Goal

What `PLAN.md` promised: everything you opened and the repositories you pin stay readable and searchable, and changes made offline are sent when you say so.

## Today

Pages are saved in `page`, forgotten after 60 days (`KEEP_PAGES`). Changes wait in `outbox`. There's no page for it, no pinned repositories, and no full-text search.

## Build

1. **Step 3 in `STEPS`** (`crates/store/src/schema.rs`): `pinned(account, repo, what, synced_at)`, and an FTS5 table `words(account, kind, repo, number, title, body, author, updated)` with `tokenize = 'unicode61 remove_diacritics 2'`. Test the migration with a copy of a real cache's shape, and
   that a cache from a newer Oxel is refused with a clear message instead of being damaged.
2. **Filling it:** when a page is saved, the text of threads, comments, discussions, READMEs, releases and commit messages goes in, in the same transaction, on the writer's thread. It leaves with the page. Signing out deletes the account's rows.
3. **Search on this Mac:** in the palette, the search page (26) and lists when offline. Words with marks in the result, `repo:`, `author:`, `is:`. Under 20 ms for 100,000 texts.
4. **Pinned repositories:** choose what's kept: open issues and pull requests with comments, the last 100 closed ones, wiki, discussions, releases, files of the default branch through a clone. Loaded in the background budget, only what changed (`since=`), with a page that shows size and age, and "Update now".
   It stops on battery below 30%, and on a phone's hotspot (`nw_path_is_constrained`).
5. **Outbox page:** each waiting change in words, with its thread, edit, take back, send now, send all. Setting `offline.send`: by itself, or ask when back online. `PLAN.md` wants "until you confirm sending" for comments and reviews written offline: that's the default for those two.
6. **If the thread changed meanwhile:** the new comments are shown before yours is sent.
7. **Being offline is visible:** one small sign in the header with since when, and dates of saved pages. No red boxes. Buttons that can't work offline are greyed out with the reason.
8. **Storage page:** what takes how much, by account and kind, how long things are kept, clear one kind. The database shrinks (`VACUUM`) when more than half is free and the Mac is charging.
9. **Encrypting the cache:** not needed with FileVault. Say that in the docs, and exclude the folder from Spotlight and Time Machine if the user wants.
10. **Prefetching:** what is in the inbox, what the mouse rests on, and what's next in a list.

## Edge cases

- Two copies of Oxel on one cache: the lock that's there has to cover the migration.
- Disk full: writing fails softly, reading goes on.
- "Offline" is decided by failed requests, not by macOS alone: hotels have networks without internet.

## Done when

With the network off: launch, inbox, a pinned repository's issues, search, a comment that waits, all work. Measured again: launch, 50 ms for a page, memory. The database with 100,000 texts stays under 500 MB.
