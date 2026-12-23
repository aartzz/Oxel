# Brief for track B

For a session that builds the specs of track B, one after the other. It works in a worktree of its own, on the branch
`track-b`, cut from `main`. The session of the other track works at the same time.

**Read first:** `CLAUDE.md`, [README.md](README.md) (the rules, and how to finish a spec), `NEXT.md` ("Next, in this order" and
"How a page gets added"), `docs/gpui-notes.md`, then the spec you are on. `PLAN.md` when a decision is unclear.

**Order:** 03, then 27, 09, 28, 30, 38, 29, 31, 32, then 33, 34, 35, 36, 37, 39, 10, then 40, 41, 42, then 44, 49, 50, 51. Skip what is built: `grep -H "^\*\*Status:" specs/*.md`.
Parts of 09, 28 and 38, and 35, 39 and 10 need spec 01 from track A. If it isn't in your branch by then, build the rest and note
what is missing.

**The other track:** never touch its branch or files. In the shared files (`route.rs`, `nav.rs`, `workspace.rs`, `action.rs`,
`demo/mod.rs`) only add lines.

**What the user said on 23 December 2026, word for word:**

- "you are now autonomous so don't stutter the process with questions". Take the sensible default, note it in the spec's
  `Status` line, go on.
- "watch out for battery and disk space, also pass this to the next agents". Every build, test run and screenshot goes through
  `tools/careful.sh`. If it refuses: commit what works, write down what is next, end your turn. Before a long piece of work look at
  `mcp__ccd_session_mgmt__get_usage`. If the 5-hour limit is above 90%, commit and stop.
- "agents should change sessions when reasonable". After two or three specs, or when the context is about half full: finish
  the spec, commit, and start one fresh session for the rest with `mcp__ccd_session__start_session` (`initiation: "user_asked"`,
  `context: "fresh"`, `use_worktree: false`). Give it this file, the next spec, and what is unfinished. Then end your own work, and don't
  archive yourself. If the app refuses to start one, go on yourself.
- "agents should use agy with neon for easy tasks". The rules are in the README. Check everything it writes.

**Before the first build,** copy a finished build folder. It takes no disk space:

```bash
mkdir -p target && cp -cRp /Users/user/Oxel/.claude/worktrees/projects/target/debug target/debug
```

**Limits that hold whatever happens:**

- With the user's real GitHub account, only read. Every change is tried on the demo GitHub in `crates/testkit`. Git commands are
  tried on generated repositories, never on the user's clones.
- Commit after each finished spec, on your own branch, and push that branch. Don't merge into `main`, open pull requests, push
  tags or publish a release.
- Commits never credit Claude, in no form.
- Never print, log or save a token or a secret. Never commit `spikes/data/`.
- Don't stop, rebuild or replace a copy of Oxel that the user runs. Delete build output only in your own worktree.

**A spec is done** when its "Done when" holds, format check, clippy and all tests pass, you looked at the pages in light and dark, its
`Status` line is updated, and `NEXT.md` has its line under "Track B". Then go on with the next one, until a limit stops you.
End with a short report: what is done, what was left out or not tried, what comes next.
