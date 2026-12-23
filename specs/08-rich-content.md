# 08 Diagrams, math, task lists

**Status:** not started · **Track:** A · **Size:** one session for steps 1 to 4, one for the rest · **Needs:** nothing

## Goal

Everything GitHub draws in a comment or README, Oxel draws too, and task lists can be ticked.

## Today

`crates/render/src/html.rs` turns GitHub's HTML into blocks. `Block::Embed { kind, source }` holds Mermaid, math, video and maps.
`crates/views/src/content.rs` shows their source as code. Task lists are drawn, but can't be clicked.

## Build

1. **Task lists.** A click ticks the box in the Markdown source and sends `Edit::ChangeComment`. Find the right one by counting
   task items in the source, skipping code blocks and HTML comments. Put that in a pure function `toggle_task(source, index)` with
   tests for nested lists, `*`, `+`, `1.`, quotes and Windows line ends. Read the source again right before
   sending, and stop with a message if it changed. Only for people who may edit (`viewerCanUpdate`). Files stay read-only.
   Dragging tasks to another place is a second step of the same function, `move_task`.
2. **Math.** `$…$`, `$$…$$` and fenced `math` arrive as `math-renderer` elements with the TeX inside. Render TeX to SVG with a Rust library.
   Compare `ratex` and `mitex` with `typst`, by how many of 50 formulas from real READMEs come out right, by size and by license. Keep
   STAGE0's rule: SVG becomes an image outside GPUI's SVG path, and the text color is the theme's.
3. **Mermaid.** The same comparison for a Rust renderer (`mermaid-rs-renderer`, `merman`, or what exists by then) over 40 real diagrams: flowcharts,
   sequence, class, state, gantt, pie. Take it if 90% look right and none crash. A diagram that fails shows its source with a line
   that says so. A click opens it large, with zoom and "Copy source".
4. **Videos.** A picture of the first frame and a play button. A click plays it inside with AVFoundation (`AVPlayerLayer` over the
   block, moved with the page) if that works with GPUI's scrolling, otherwise in QuickTime. Decide after an hour of trying.
5. **Maps.** GeoJSON and TopoJSON drawn as shapes on a plain background: points, lines, areas, with zoom to fit and no map tiles. Tiles would
   send what the user reads to a third server.
6. **STL and 3D.** A still picture from three sides with simple light, drawn on the CPU, and the size of the object. No turning.
7. **Color dots.** A code span with a color such as `#0969da` gets its dot. **Footnotes** jump there and back. **Issue and code
   links** that GitHub expands into a box with lines keep that box.
8. **Images:** a click opens the picture large, with zoom, "Copy image" and "Save as…". `<picture>` follows light and dark. GIFs
   play while visible and stop when the user reduces motion.

Nothing here runs code from a comment, and nothing is loaded except from the address GitHub gave.

## Edge cases

- Rendering happens off the main thread and is cached by the hash of the source and the theme. The place keeps its height once
  known, so the page doesn't jump.
- Limits: 50 KB of source, 1 second, 20 megapixels. Beyond that, show the source.
- The size of the program: note it before and after. More than 15 MB for one renderer needs a good reason.

## Done when

`spikes/data` has 50 documents from Stage 0. Compare those with embeds with github.com side by side. Memory with ten tabs stays
below 250 MB. Ticking a task on the demo survives a refusal and an edit by someone else.
