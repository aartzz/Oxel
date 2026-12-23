# 47 Link-out counter

**Status:** not started · **Track:** A · **Size:** a quarter of a session · **Needs:** nothing. Good to do early

## Goal

`PLAN.md`: "Every link-out uses the same visible button. A counter kept only on your machine shows which gaps you hit most, which tells us what to build next."

## Today

Neither exists. `cx.open_url` is called in many places: `nav.rs`, `home.rs`, `header.rs`, `code/title.rs`, `code/refs.rs`, `code/file.rs`, `profile.rs`, `inbox.rs`, `repo_list/draw.rs`, `project/mod.rs`, `actions/run.rs`, `refused.rs`, `updates.rs`.

## Build

1. `hub::leave(account, url, reason, cx)`: counts, then opens the browser. `reason` is a value of `enum Gap`, such as `Wiki` or `BranchProtection`, never the address: so the counter knows nothing about repositories. All calls above use it, except links a person wrote in a comment.
2. `bits::outside(label, gap, url)`: one button with the arrow icon that says "opens github.com" to VoiceOver.
3. Kept in the store setting `link_outs` as a count by gap and month.
4. Settings, "What opens in the browser": the list, by number, with the spec that would build it, and "Copy as text" and "Reset".
5. A test looks through `crates/views` and `crates/app` for `open_url` outside `hub.rs` and fails, with a list of allowed places.

## Done when

Clicking each entry of "More" on the demo counts one. Nothing in the setting names a repository or a person.
