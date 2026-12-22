# Next: the first slice of Stage 1

Sign in with GitHub and see your real inbox.

1. Run `git init` and set up a Cargo workspace. Create only the crates from `PLAN.md`
   that this slice needs. `spikes/` stays its own workspace.
2. `github`: device-flow login with Oxel's Client ID, tokens in the macOS Keychain, one
   place that renews them. Several accounts from the start.
3. `store`: SQLite cache for accounts and notifications, with change notices to views.
4. `sync`: poll notifications every 60 seconds with conditional requests.
5. `app`, `ui`, `views`: a window with an account switcher and the inbox, drawn from the
   store and never from the network.

**Done when:** signing in works, the real inbox opens from the cache in under 500 ms, it
opens offline, and it survives a restart. Measure these, and check the interface through
gpui-kit's driver.

**After this slice:** themes, tabs, command palette, settings file, CI, signed builds,
automatic updates.

**Agreed with the user:** GPL-3.0-or-later. Commit locally and push to the private
`froziiik/Oxel` repository. With the user's real account, only read: no comments,
reviews, merges or marking as read. Test those against a fake server.

Update this file when the slice is done.
