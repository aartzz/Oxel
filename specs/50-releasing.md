# 50 Releasing Oxel

**Status:** not started · **Track:** B · **Size:** one session, the rest once there's an Apple Developer account · **Needs:** the user for the account and for making the repository public

## Goal

Someone who isn't us can install Oxel, find their way, and get updates.

## Today

`tools/bundle.sh` makes the app, `crates/views/src/updates.rs` says that a newer version is out. The repository is private.

## Build now

1. **Release by tag** in CI: universal program (arm64 and x86_64), `.dmg` with a background and a link to Applications, checksums, notes from `CHANGELOG.md`. As a draft. **Publishing and pushing a tag are the user's.**
2. **Signing and notarization** ready behind secrets that aren't there yet: `codesign --options runtime` with entitlements, `notarytool`, `stapler`. Without the secrets, it makes an unsigned one and says so.
3. **Updates:** download, check the signature (`minisign`, public key in the app), replace the app, start again with the same tabs. Only the public key goes in the repository. Setting: by itself, tell me, never. Channels: stable, preview. Works only in a signed app: until then tested with a local server.
4. **First start:** three steps: sign in (with what each permission is for), choose theme and density, find clones. "Try it without signing in" shows the demo's content from the app itself, or public pages.
5. **Help in the app:** a page with keys, search words, rules with examples, where the files are, what opens in the browser and why.
6. **For the repository:** README with pictures from the demo (never real content), install, build, privacy (what is sent where: only GitHub), "not affiliated with GitHub", `CONTRIBUTING.md` with how a page gets added, `SECURITY.md`, `CODE_OF_CONDUCT.md`, issue forms, `CHANGELOG.md`, credits of all libraries from
   `cargo about` and in the app.
7. **Checks:** `cargo deny` for licenses and known holes, `cargo machete`, a build from a clean copy, `cargo audit` weekly.
8. **Homebrew cask** file, ready to propose. **A small website** as one static page in `site/` for GitHub Pages, without any tracking.
9. **Languages:** all words of the interface go through one macro into a table by key. English only at first. Dates and numbers follow the system. Do this last: it touches every file, so not while another track is working.

## For the user

- Apple Developer account, 99 dollars a year: signing, notarization, share extension, alerts with pictures.
- Making the repository public, the first tag, the domain, and what to tell the world.
- A look by a lawyer before money is ever involved (in `PLAN.md`).

## Done when

The release job also starts by hand (`workflow_dispatch`) and then only builds the `.dmg` as an artifact: no tag, no release. Run it that way, and `tools/bundle.sh` here. A new user account on this Mac can start from it and get to the inbox. Everything under "For the user" is a list in `NEXT.md`.
