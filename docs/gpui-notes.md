# GPUI notes

Learned in Stage 0 with gpui 0.3.0 and gpui-kit 1.1.0. Check again after an upgrade.
File names such as `bin/comment.rs` and `richtext.rs` refer to the Stage 0 prototypes, which aren't in the
repository. Their ideas live on in `crates/ui` and `crates/render`.

## Drawing

- **Draw long content row by row** with `list`, one row per block. Drawing a whole
  comment at once took up to 38 ms. By block it took about 15 ms at worst.
  See `Page::row` in `bin/comment.rs`.
- **Row borders:** a child's top margin leaks out of its row and breaks a card's border.
  Making the row `flex().flex_col()` fixes it.
- **Cut very long lines.** One 197,531-character line stalled drawing for 30 to 40 ms.
- **Unfocused windows drop to about 30 fps.** That is good for the app. For benchmarks
  set `inactive_frame_interval: None` in `WindowOptions`.
- **Highlight off the main thread**, newest request first. See `bin/diff.rs`.

- **A border is painted over the children,** so a tab can't hide the line below it with a
  negative margin. Draw the line as an absolute first child instead.
- Something that moves out of its page needs `overflow_hidden()` on the page, or it's drawn over
  the header. `deferred` children still show outside.
- **A tip or menu inside a box with `overflow_hidden()` is cut off.** Put it in `deferred(anchored().snap_to_window_with_margin(px(8.)))`:
  it's drawn over everything and stays inside the window. See `Chart::tip`.
- To measure children, use `on_children_prepainted`, and change state from there in `cx.defer`.

## Text

- **Clicks ignore text alignment.** `position_for_index` and `index_for_position` assume
  left-aligned text. Center the element, not the text.
- **Wrapped lines:** the first index of a wrapped line is reported at the end of the
  line before. `richtext.rs` works around it when drawing code backgrounds.
- **Selecting across blocks:** give every block its own `TextSelectionHandle`. A shared
  handle keeps only the last block. Set `document_order` so copied text is in order.
- **Selection across a scrolling list:** gpui-kit forgets text that isn't drawn. Put
  `ui::keep_selection` around every list with `RichText` in it. It keeps the two ends
  alive and takes the text in between from the page. `RichText::order` must follow the
  rows, because everything between two places counts as selected.
- gpui-kit's `SelectableText` can't change font inside a line, so inline code needs our
  own element. See `richtext.rs`.
- gpui-kit's HTML renderer has no checkboxes, collapsible sections or GitHub code
  colors. `html.rs` parses GitHub's HTML into blocks with all three.
- **Pointer over text:** moving inside an element draws nothing anew, so a cursor that depends on the place needs a
  `notify` when it changes. `RichText` shows the text cursor and, over links, the hand. Something clickable
  around it gets `ui::hand_over_text()` as its last child, or it loses its hand.
- **Table columns:** measure the text with `shape_line`. Guessing from character counts
  wraps too early. See `Draw::columns`.

- `StyledText::with_highlights` needs sorted ranges that don't overlap, in bytes.

## Lists

- Rows need `w_full()`. Focusing a field in a row that isn't drawn does nothing.
- A row must not ask its own `ListState` anything, such as `item_count()`: the list is borrowed
  while it draws its rows, and the app crashes.
- Sideways scrolling: `with_width_from_item(...)` and
  `with_horizontal_sizing_behavior(Unconstrained)` on a `uniform_list`.
- A hidden tab isn't drawn, so timers started from `render` stop.
- Nor can a row change the list, with `splice` or `remeasure`. Loading the next page from a row
  has to wait with `cx.defer`.
- `scroll_to_reveal_item` guesses the height of rows that were never drawn, and stops too early after many
  were added. `LogView::settle` scrolls over a few frames, by `bounds_for_item`.
- `window.request_autoscroll(bounds)` only moves a `list`. A plain `overflow_y_scroll` ignores it and needs a `ScrollHandle`
  through `track_scroll`. `content::come_into_view` is for lists, and the editor's `scroll()` for forms around a preview.
- What depends on where rows ended up can be drawn in the same frame: a `canvas` after the list
  sees `bounds_for_item` and `max_offset_for_scrollbar`. `RepoList::frame` draws its box so.
- **A row that loads the next page while it's drawn must only redraw if it really asked for one.** With `cx.defer` and an
  unconditional `cx.notify()`, every redraw causes the next one until the page is there, or forever if it fails: a busy core,
  and a test that never ends. See `Paged::more` in `views/src/org/mod.rs`.

## Keyboard and focus

- **If the focused element isn't drawn, no shortcut reaches the window.** `Workspace` gives
  the keyboard back to the page with `on_focus_lost`. A page's `focus_handle` must return
  something it is drawing right now.
- Global `cx.on_action` handlers run only when no window handled the action. Never dispatch
  the same action to the window from there: that goes round forever. See `in_workspace`.
- A dialog is drawn outside of `Workspace`. An action from a button in a dialog only reaches it through such a global handler.
- `!Input` looks at the whole focus stack, but `A && B` must match one element. Write
  `"Thread > Input"`.
- A page's own key bindings win over `capture_key_down`. Give a popover its own
  `key_context`, and bind its keys last.
- `cx.intercept_keystrokes` runs before key bindings. Recording a shortcut needs it.
- Alert dialogs focus Cancel first.

## Windows

- macOS keeps the app running without a window, so `app.on_reopen` must open one.
  `gpui_kit::open_window` is asynchronous.
- `cx.active_window()` is `None` while another app is in front.

## Compiler traps

- With `gpui_kit::*` imported, a test module needs `use core::prelude::v1::test;`.
  Otherwise: "recursion limit reached while expanding `#[test]`".
- A `Div` needs `.id()` before `.role()`. `.disabled()` needs `Disableable`, `.small()`
  needs `Sizable`.
- Watch text fields with `cx.subscribe` and `InputEvent::Change`, not `cx.observe`.

## Images and memory

- For file-backed GIFs and animated WebP, `RecentImages` in `crates/ui/src/images.rs` decodes
  frames on a worker. It keeps only the first frame when the animation reaches its pixel
  budget (48 MiB per image) or 1,024 frames. GPUI's default loader collects every frame
  before eviction can run. The original file stays intact. The budget excludes decoder
  scratch space and GPU textures, and several visible images can exceed it together.
- GPUI keeps every decoded image, in memory and on the GPU. `Lru` in `bin/comment.rs`
  drops ones not used for a second.
- **Shrink images to display size before loading them.** This saved more than the cache
  limit did. After six passes over 109 documents: 266 MB with images, 104 MB without.
- **GPUI's SVG support loads every system font.** Convert badges to images first.
  macOS's `sips` works for most, but it left one Deno badge blank.
- An SVG shown with `img()` is rasterized at twice the size the file gives itself, whatever
  size it shows at. Oxel's emblem took 54 MB until its `width` and `height` said 32.

## Title bar and header

- A pressed button inside the title bar must call `cx.stop_propagation()` on mouse down, or
  the window moves with the pointer.
- gpui-kit's `TitleBar` grows with what is in it. Give a row that should shrink the width of
  the window, less the 80 points of the window's buttons.
- A border is drawn over the element's children. A badge on a button's corner has to be next
  to the button, not in it.
- `Hsla::opacity` multiplies what the color has already.
- `sh` gives a program started with `&` no input. `tools/shot.sh` hands it over by itself.

## Sizes and spacing

- **gpui-kit sizes its controls in rems and expects a rem of 16.** Its `Root` sets the rem to
  `theme.font_size`. With our text size of 14 there, every button, field and menu came out
  an eighth too small. `ui::theme` therefore sets `font_size` to the text size times 16/14.
- Use `ui::Button`, not the kit's: 32 high with 14 px text, `.small()` 28 with 12 px,
  `.xsmall()` 24 with 12 px. Fields are 32 high, so a button beside a field has no `.small()`.
- Menu rows come from `ui::menu_item`, which gives icons 16 px and room before the words.
- Pages use the pieces in `views::bits`: `page_column` or `page_row` (1216 wide at most, in
  the middle), `gutter` (32, 24 or 16 by window width), `heading` (20/32) and `subheading`
  (16/24). A `list` puts its rows at the left, so its rows need `page_row`.
- **No list touches the window's edge.** With `view.lists = "page"` (default), major lists put
  their heading, search and filter bar in row `0` of the same virtual `list`, framed per row inside
  `page_column` or `side_column`, so the whole page scrolls together (see `RepoList` and
  `ActionsPage`). With `view.lists = "box"`, or for tool views, a list scrolls inside `list_box`,
  a box that ends where its rows do (it needs their height, so rows and headings have fixed ones,
  and the last row has no border). Rows that wrap have no fixed height: see `RepoList::frame`.
  Beside a sidebar the box goes in `side_column` (24 at the sides, 16 in small windows). The inbox
  has 16 everywhere, as on github.com.
- A project is the exception: like on github.com its table, board and roadmap fill the window.
- Text is 14, small text 12, and nothing is smaller. READMEs, release notes and Markdown
  files are 16: `Draw::document()`.
- A row's bottom border doubles the box's own border on the last row. Put the rows in a
  `vstack(0.).mb(px(-1.))` inside a box with `overflow_hidden`.

Measured on github.com at 1240 points wide:

| Part | Size |
|---|---|
| Buttons beside the repository's name | 28 high, 12 px text |
| Branch button, Go to file, Code | 32 high, 14 px text |
| Row with the last commit | 54 |
| File rows | 41 |
| Pull request title | 32/40, in a narrow window 24/32 |
| Pull request, slim bar after scrolling | 58 |
| Pull request sidebar | 320 wide |
| Workflow runs, room beside the box | 24, below about 1000 points 16 |
| Workflow runs, widest column | 1280 with that room, in the middle |
| List of projects | head 64, rows 85, with a description 114 |
| Project, tabs of its views | 37 high, padding 8/16 |
| Project table | head 34, rows 37, groups 44, number column 60, others 200 |
| Project board | columns 350 wide, 8 apart, head 44, cards with padding 12 |
| Project roadmap | bar 32, days 24, rows 40, left part 480, a day is 48 in Month zoom |

## Scrolling sideways, dragging, fields in a page

- **A box with only `overflow_x_scroll` also moves sideways when the wheel turns down.** Add
  `restrict_scroll_to_axis()`, or a list inside it can't be scrolled straight.
- What `on_drag` draws is outside of the page. It gets no text color, so set one.
- `on_drag_move` only comes when the pointer moves. For scrolling at an edge, note the place and
  let a timer scroll until `cx.has_active_drag()` is false. After scrolling, work out again what is
  below the pointer (`ListState::bounds_for_item`). A positive `scroll_by` moves down.
- `anchored()` in a row that centers its children opens over the row. Put it in a
  `div().absolute().top(height)`.
- An Escape for `Page > Input` also takes it from every menu with a field on that page. Give the
  field its own `key_context` and bind `ThatField > Input`.
- A page that changes its own address after loading adds a step to Back, which then leads nowhere.
  `Route::Project` therefore keeps `view: None`.

## Checking the interface

`tools/shot.sh` builds the app with gpui-kit's driver and controls it through standard input, read-only:

```bash
printf 'wait 900\nclick 130 218\nscreenshot /tmp/shot.png\nquit\n' | OXEL_HOME=/tmp/oxel-shots SIZE=1240x860 tools/shot.sh
```

Other commands include `drag`, `down`, `move`, `up`, `scroll x y dx dy`, `key` and
`click x y right`.
Click positions are points. Screenshots are twice that size.

Elements can be named: `click label:"Save search"` or `click id:record-shortcut`. Everything
clickable needs a `.role()` and an `.aria_label()`, for this and for VoiceOver. A label is only
found on a `Button`. Anything else needs its position.

macOS kills a program whose file was overwritten in place. Delete it before copying a new one.

Frame times come from `FrameTimingCollector` in gpui-kit's `profiler` feature.

A long list only knows the heights it has drawn, so one `scroll` doesn't reach the end. Send it several times with a short `wait`.

A page that needs the hub can be tested in a window: `Hub::install` with a store in a temporary folder and an engine whose
address leads nowhere. `editor/files.rs` does this, and pastes through `cx.write_to_clipboard` without touching the user's.

Only a window in front hears that something lost the keyboard. The driver's window isn't, so a field that saves on `InputEvent::Blur` doesn't there.
In a test, call `window.activate_window()` first.

`Textarea::on_paste` sees everything that is pasted. `true` keeps the text field from pasting too.

A Mac alert's buttons can't be clicked by the driver. `TestAppContext` has `shown_system_notifications` and `delivered_system_notifications`, if the test calls
`cx.set_app_identity` first. Give all alerts the same buttons: macOS replaces the whole set when an app names new ones, and older alerts lose theirs.

Two runs of `tools/shot.sh` at once replace each other's app. Build once, then start `target/debug/Oxel.app/Contents/MacOS/oxel`
twice, each with its own `OXEL_HOME`. `icon_button` isn't found by label either.

A saved answer's key must not contain `#`: it marks further pages, and changes are announced without what follows it.

**The driver draws a hidden window itself, every 16 ms, for as long as a `wait` runs** (`driver/runtime.rs` in gpui-kit). GPUI asks for no
frames there, and neither does Oxel. Measured on 24 December 2026 with a debug build over 10 seconds, on the inbox: 1.7 to 1.8 s of CPU
during a `wait`, 0.02 to 0.03 s without one, minimized or not. So never measure idle CPU during a `wait`: send nothing and compare
`ps -o time= -p PID`. A window counts as hidden when others cover it, or when the display sleeps.
