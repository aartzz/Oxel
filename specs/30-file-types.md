# 30 File types

**Status:** not started · **Track:** B · **Size:** one session · **Needs:** nothing, shares parts with 08 and 14

## Goal

Files that Oxel can't show today open natively, as github.com shows them, or better.

## Today

`crates/views/src/code/file.rs` shows text, Markdown and images. Everything else offers the browser.

## Build

Each kind is a function from bytes to blocks or a table, in `crates/render/src/files/`, off the main thread, with a limit on time and size. One module and one test file each.

| Kind | How |
|---|---|
| CSV, TSV | Table with a fixed head, sorting, search, and the raw text. Only visible rows are drawn. A wrong number of cells is marked with its line |
| Jupyter (`.ipynb`) | Cells: Markdown through `POST /markdown`, code with colors, results as text, pictures, tables from HTML through `html.rs`. No scripts |
| PDF | macOS's PDFKit draws pages to pictures: page number, zoom, search, copy text. On other systems, download |
| Images | svg, png, jpg, gif, webp, avif, heic, ico, tiff, bmp: with zoom, size, background light, dark or checkered |
| Video, sound | As in spec 08 |
| Fonts | A sheet with letters in several sizes |
| STL, OBJ | As in spec 08 |
| GeoJSON, Mermaid | As in spec 08, for whole files |
| AsciiDoc, reStructuredText, Org | GitHub's own HTML: `GET /repos/{owner}/{repo}/contents/{path}` with `Accept: application/vnd.github.html+json` |
| JSON, YAML, TOML, XML | Colors as today, plus folding, and the path of the field under the pointer |
| Archives | The list of files in a zip or tar, from its directory. Nothing is unpacked |
| SQLite | Tables and the first 1,000 rows, read only |
| Office files | Quick Look through `QLPreviewPanel`, from a file in `OXEL_HOME/scratch`, see spec 27 |
| Anything else | Quick Look, a hex view of the first 64 KB, download |

- Files over 1 MB: `contents` gives no text up to 100 MB, but `Accept: application/vnd.github.raw+json` does. Larger ones aren't in the API.
- **LFS:** a pointer file shows its size. Get the content from the clone, or with `POST https://github.com/{owner}/{repo}.git/info/lfs/objects/batch`. That's another address than the API, so look at how the token is allowed there, as with uploads in
  spec 28. If in doubt, only from the clone.
- Files are never opened by themselves. Quick Look runs outside the app, in macOS's sandbox.

## Done when

The demo has one file of each kind. A CSV of 100,000 rows scrolls without dropped frames. A broken file of each kind shows its message and doesn't crash: test with cut-off bytes.
