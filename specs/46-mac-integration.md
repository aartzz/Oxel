# 46 Mac integration

**Status:** not started · **Track:** A · **Size:** one to two sessions · **Needs:** nothing

## Goal

Oxel behaves like an app that belongs on a Mac.

## Build

1. **Several windows:** Cmd-N, drag a tab out and into another window, "Move to new window", each window with its size, screen and tabs after a restart. State now lives in one `Workspace`: list what is shared (hub, store) and what belongs to a window first.
   This isn't split panes or named workspaces, which were turned down.
2. **Links:** the address `oxel://github.com/…` and opening `https://github.com/…` from other apps. macOS has no way to be the browser for one site only, so: the Services menu "Open in Oxel", a share extension for Safari's menu if it can be signed without an account, and a bookmarklet that
   changes the address to `oxel://`.
3. **Menu bar item** (off from the start): unread count, the last ten, waiting reviews, running checks. A click opens it, Option-click opens the inbox.
4. **Dock:** a badge with unread (setting: all, only for me, none), a menu with recent repositories and "New issue", progress while a run is followed.
5. **Alerts** with buttons: spec 22. Grouped by repository, with the picture of the sender.
6. **Shortcuts and scripting:** App Intents need Swift, so offer the command `oxel` first: `oxel owner/repo#12`, `oxel inbox --json`, `oxel open .`, `oxel review`. It talks to the running app through a socket in `OXEL_HOME` that only the user can read. Then Shortcuts and Raycast can use it.
7. **Spotlight:** threads and repositories from the cache through `CSSearchableIndex`. Off from the start, and private repositories only if chosen.
8. **Share and drag:** the macOS share menu on every page, dragging a tab or row as a link, a file out of the file list, a picture out of a comment. Dropping a folder opens it as a clone.
9. **Handoff:** `NSUserActivity` with the github.com address, so that an iPhone nearby opens the page in Safari.
10. **Print and PDF:** threads, READMEs, diffs, without the app's bars.
11. **Look:** full screen, Stage Manager, tiling, zoom with Cmd-plus, accent from macOS as a choice, a dark icon. Text services: Look Up, Speech.
12. **Start at login** (off), and hiding instead of quitting when the last window closes (setting).
13. **Settings through a file for administrators** isn't planned.

## Edge cases

- An `oxel://` address comes from outside: it may only open a page, never change anything.
- The socket checks who is connecting (`getpeereid`), and has no command that changes GitHub without a question in the app.
- Everything here must be `cfg(target_os = "macos")`, with something sensible elsewhere.

## Done when

Two windows with ten tabs each survive a restart, within the memory limit. Each point was tried by hand in a signed build, and the list of what couldn't be tried is in `NEXT.md`.
