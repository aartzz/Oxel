# Contributing to Oxel

Start with the [build instructions](README.md#build-it) and [testing guide](docs/testing.md).
Reproduce bugs with the demo or a disposable Git repository. For a security issue, use
[private reporting](SECURITY.md).

## Adding a page

1. Define GitHub response types in `crates/github`. Account for fields that may be absent.
2. Add reads and changes in `crates/sync`. Test them against demo responses in `crates/testkit`.
   Check what the user sees when a request fails or the cache is empty.
3. Build the view from cached data and request refreshes through the sync engine.
4. Connect the route, workspace and navigation. Test URL round trips and check the page in
   light and dark themes. The [page recipe](docs/adding-things.md#a-page) lists the files and examples.

## Before opening a pull request

Run the [workspace checks](docs/adding-things.md#before-a-commit). Include a regression test for a bug
and update the affected documentation. Describe what changed, which systems you tested and what you
couldn't verify. Use demo content in screenshots.
