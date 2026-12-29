# Adding things

Recipes, with the files to touch in order. Why it works this way is in [architecture.md](architecture.md). Which file does what
is in [where-is-what.md](where-is-what.md).

**Contents:** [A page](#a-page) · [Something to read](#something-to-read-a-want) · [A change](#a-change-an-action) ·
[An address](#an-address-a-route) · [A setting](#a-setting) · [A shortcut](#a-shortcut) · [An icon, a color, a theme](#an-icon-a-color-a-theme) ·
[A permission](#a-permission) · [Demo content](#demo-content) · [Before a commit](#before-a-commit)

## A page

GitHub Actions is the best example of a whole area, and `crates/views/src/actions/caches.rs` the best small page.

1. **Types** of GitHub's answers: `crates/github/src/<area>.rs`. Give fields a default where GitHub may leave them out, so one missing field
   doesn't cost the page.
2. **Wants**, and changes if there are any: `crates/sync/src/<area>.rs`. See below.
3. **Demo answers**: `crates/testkit/src/demo/<area>.rs`. Without them the page can't be seen or tested.
4. **Tests**: `crates/sync/tests/<area>.rs`.
5. **The page**: `crates/views/src/<area>/`. Implement `Page`, `Focusable` and `Render`. Export it in `crates/views/src/lib.rs`.
6. **The route**: `crates/views/src/route.rs`. See [An address](#an-address-a-route).
7. **Opening it**: a line in `Workspace::build`, in `crates/app/src/workspace.rs`.
8. **A way there**: `crates/views/src/nav.rs` for a tab of a repository, else a link on another page. Replace the button that opened github.com, and
   its `Gap` in `crates/views/src/leave.rs` if nothing else needs it.
9. **`FEATURES.md`**: move the line to "available".

The skeleton, as in `CachesPage`:

```rust
pub fn new(account: u64, repo: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
    cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| match change {
        Change::Page(account, key) if *account == this.account && this.keys.contains(key) => this.reload(cx),
        Change::Outbox(account) if *account == this.account => this.reload(cx),
        _ => {}
    })
    .detach();
    // … build `this`, then:
    this.reload(cx); // what is saved, at once
    this.ask(15, cx); // what is older than 15 seconds, from GitHub
    this
}

fn want(&mut self, want: Want, max_age: u64, cx: &App) {
    self.keys.insert(want.key());
    hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
}
```

What every page needs:

- **Five states:** normal, loading, empty, failed, and offline with what was saved. `code::state_box` draws the last four.
- **Refused changes** with their message: `refused::banners`.
- **No button without the right to use it.** GitHub says so with `viewerCan…` in GraphQL, and `permissions` in REST.
- **Nothing slow in `render`.** Read and sort in `reload`, and keep the result.
- **GitHub's sizes**, from `crates/views/src/bits.rs` and [gpui-notes.md](gpui-notes.md#sizes-and-spacing).
- If it should notice news by itself, `pace::keep_looking`.
- **Find in page (`Cmd-F`):** store a `find::Find`, implement `find::Findable` (`look`, `go`, optional `left_out` and `give_back_focus`), add `Findable` to the page's `key_context`, handle `find::{Open, Next, Previous, Close}`, and render `find::bar` when open. Call `find::refresh` when content changes.

## A card when pointing at something

`cards::pointed(element, account, Subject::Person { login })` shows a card when the pointer rests on the element for half a second.
`bits::login`, `bits::face` and links in rendered text do it by themselves. The element should be as large as the name, not as the row, and
two of them should not lie inside each other. A new kind of card needs a `Subject` and a query in `crates/sync/src/cards.rs`, a type in
`crates/github/src/cards.rs`, a drawing in `cards/draw.rs`, and an answer in `testkit/src/demo/cards.rs`. One card is one request, and
within ten minutes nothing is asked twice.

## Something to read: a Want

A function in `crates/sync/src/<area>.rs` that returns a `Want`. Views call it both to ask and to read, so the key is always the same:

```rust
pub fn comments(id: &str) -> Want {
    Want::rest(format!("/gists/{id}/comments?per_page=100"))
}
```

- `Want::rest` for a whole list, `Want::One` if the first page is enough.
- For GraphQL, `Want::Graph` with a name that nothing else uses. Long queries go in a `.graphql` file beside the module.
- Encode names with `wants::encode`, and paths with `code::encode_path`.
- No `#` in a key.
- If a 404 means "there is none", add the address to `empty_on_404` in `crates/sync/src/pages.rs`.
- Two pages that need the same thing use the same want.

Read it with `store.page_as` (one answer), `store.list` (all pages of a list) or `hub.saved` (parsed once, for what is drawn all the time).

## A change: an Action

First decide the way. If it carries a secret, or must not happen hours later, it goes straight to GitHub: copy `crates/sync/src/hooks.rs`,
with `crates/views/src/repo_settings/direct.rs` on the page. Everything else goes through the outbox:

1. A variant in the area's `…Change` enum, for example `GistChange` in `crates/sync/src/gists.rs`. It's saved as JSON, so a new field
   on an old variant needs `#[serde(default)]`.
2. Its `apply`, `send`, `touches`, `repeatable`, and `fine_if_gone` for deleting.
3. Only for a new area: a variant in `Action`, and a line in **each** of `patch`, `send`, `touches`, `repeatable` and `fine_if_gone` in
   `crates/sync/src/action.rs`.
4. The page calls `engine.act(account, action)`. A form that opens what it made calls `engine.create` and waits for `created:<id>`.
5. The page shows refused ones. `refused` and `what_failed` in `crates/views/src/actions/mod.rs` show how.
6. The demo learns the change, and a test covers it.

**Traps:**

- The compiler doesn't notice a missing line in `touches`, `repeatable` or `fine_if_gone`. A variant that isn't mentioned in `repeatable` counts as
  safe to send twice, which is wrong for anything that adds something.
- `apply` also runs on every answer that arrives while the change waits. An answer may have the change already, so compare
  before counting up: see `Star` in `crates/sync/src/gists.rs`.
- `apply` patches JSON, not types. The same thing can be in several answers, such as the thread and a list. Patch all of them.
- What only GitHub can know, such as a new number, isn't invented. `apply` does nothing then.
- If it isn't `repeatable`, teach `recover_created` in `action.rs` to find out whether it arrived.

## An address: a Route

All in `crates/views/src/route.rs`:

1. A variant in `Route`. Field names matter: open tabs are saved as JSON.
2. `Route::url`, the address on github.com.
3. `Route::from_url`, the way back. Addresses that Oxel has no page for return `None` and open in the browser.
4. `Route::title` and `Route::icon`.
5. `Route::section`, if the page belongs to a repository. That is which tab is lit.
6. `Route::same_page`, if several routes are parts of one page. Then the page needs `route` and `go` too.
7. A line in the test `addresses_round_trip`. If the address used to open in the browser, a test may still say so: move it.

A page that is always in a tab of its own goes in `has_own_tab`, in `crates/app/src/workspace.rs`.

## A setting

For something a person chooses, and might write by hand. What Oxel only remembers uses `store.set_setting` instead:
see [Saved keys](where-is-what.md#saved-keys).

In `crates/settings/src/lib.rs`:

1. The field, in `cfg_struct!`.
2. Its default, in `defaults!`.
3. Reading it, in `Settings::parse`. A wrong value becomes a `Problem` and normally keeps the default. An invalid `history.record` pauses recording. Keep this device-specific choice out of portable settings.
4. A commented line in `TEMPLATE`.

Then a test in `crates/settings/tests/settings.rs`, and a row in the section of the settings where people would look for it, in
`crates/views/src/settings_page/`. The rows are in `rows.rs`: `toggle_row`, `segmented` for a few choices, `stepper` for a number, `menu_row` for
a long list, and `row` for any other control. They go into a `group` with a heading, and write with `set(&["table", "option"], value, cx)`. Read it from `hub(cx).read(cx).settings`. Something that lives longer than a page listens to `SettingsChanged`.

**A new section** starts with an entry in `AppSettings`, in `crates/views/src/route.rs`: the variant, its place in `ALL` and its name. The compiler then
asks for its icon and its view in `settings_page.rs`. The view is a module in `settings_page/` that draws `rows::page`: `alerts.rs` is the shortest example.
`Route::Settings(section)` leads there from anywhere.

## A shortcut

- For the whole app, declare the action in `crates/app/src/workspace.rs`, add a handler and a `key` in `crates/app/src/keys.rs` (`table`). Add a menu item in `set_menus` if needed.
- For a page, add the action and handler in its module. Return a `key` from its `keys()` with the shortcut, action, context, button name and section. Include a new module in `crates/views/src/keys.rs` in dispatch order. Exclude `Input` for plain letters and sequences.
- Write it as on a Mac, with `cmd`. Linux and Windows get `ctrl`, or `ctrl-alt` when it has both. A test in `crates/app/src/keys/tests.rs` finds clashes. For clicks use `modifiers().secondary(cx)`.
- Name things as on a Mac too, in `ui::mac!("…")`: "this Mac", Finder, the Trash.
- To put an action of a page into the palette, return it from `Page::actions`. Its button and the palette must share one condition, as in `crates/views/src/thread/offers.rs`, and running it looks again whether it still holds.
- Check the binding order in `crates/app/src/keys/tests.rs`. Settings and the `?` dialog use these names.

Read [Keyboard and focus](gpui-notes.md#keyboard-and-focus) first. A shortcut that does nothing is nearly always a focus problem.

## An icon, a color, a theme

- **An icon** from GitHub's Octicons: `crates/ui/src/icons.rs` is generated from `crates/ui/assets/octicons/`. Add the file there and run
  `python3 tools/primer/generate.py`.
- **A color** from GitHub's Primer: add its name to `tools/primer/tokens.txt` and run the same script. It becomes a field of `Palette`.
  Check that `crates/ui/src/theme/schemes.rs` gives it a value for the other themes.
- **A theme**: a `Scheme` in `crates/ui/src/theme/schemes.rs`, and a credit in `tools/themes/CREDITS.md`.

In a page always `cx.palette()`. What is green or blue only because it's GitHub's color follows the accent color: the primary button and the contribution
graph. What is green because it means something, such as "open", uses `fg_open` or `fg_success`.

## A permission

`SCOPES` in `crates/github/src/auth.rs` is what every sign-in asks for. A new one reaches an account only when the user signs in again, so:

1. Ask `engine.has_scope(account, "…")`, or `needs_scope` of the page's state.
2. Explain what it's for and offer the action `SignInAgain`. `names_need_sign_in` in `crates/views/src/profile.rs` shows how.
3. Put its meaning in words in `crates/github/src/scopes.rs`.

A powerful one, such as deleting repositories, is never in `SCOPES`. `SignInAgain { add, .. }` asks for it when the user first wants the feature.

## Demo content

The demo is a GitHub with memory: a change is applied and the next read shows it. A new area is a module in `crates/testkit/src/demo/`:

1. A function `handle` that gets the method, the parts of the path, the query and the body, and returns `Some((status, json))` or `None` if it isn't meant.
2. A call to it in `handle_request` in `demo/mod.rs`. The first one that answers wins, so a general handler must not come before a special one.
   GraphQL goes to the `handle_graphql` functions.
3. State that changes, as a field of `DemoState`.

Teach it refusals as well. Names and texts are invented. Never copy content of real people or repositories into it.

## Before a commit

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

- Look at a change to the interface in the running app or with `tools/shot.sh`, in a light and a dark theme.
- If a file moved, a page was added or a rule changed, update these documents in the same commit.
- Code style: comments say why, not what. A test's name is a sentence about the behavior.
