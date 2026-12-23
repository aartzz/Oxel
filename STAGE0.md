# Stage 0 results

Measured 23 December 2026 on an M2 Pro with 16 GB RAM, macOS 27 and a 120 Hz display.
The prototypes are in `spikes/` and are throwaway.

**Verdict: keep GPUI.** The two questions that could have ruled it out both passed.
Oxel's own login works too. One detail is left for Stage 1: what a blocking
organization answers.

| Question | Answer |
|---|---|
| 1. Smooth 50,000-line diff? | **Yes.** 120 fps, at most 1 missed refresh in about 1,000 |
| 2. Do comments and READMEs look right? | **Yes**, with a list of small fixes |
| 3. Does login work, even in blocked organizations? | **Yes for login**, notifications and renewal. No organization has blocked us yet, so that answer is still unseen |
| 4. Memory against the browser? | **About half** for the same content, but 16 MB over our target at worst |

## 1. Diff

A real diff of cli/cli, highlighted, 50,161 rows.

| Scrolling | Draw time, typical / slowest 1% | Memory |
|---|---|---|
| Reading speed | 1.25 / 3.05 ms | 120 MB |
| Hard fling | 1.54 / 3.52 ms | 128 MB |
| Random jump every frame | 1.81 / 5.07 ms | 136 MB |

- A frame at 120 Hz allows 8.3 ms.
- The first run missed no refresh because of our drawing. Two repeat runs each missed
  one during the reading scroll, from a single slow frame. The cause isn't known yet.
- Wrapped lines also hold 120 fps. So does the full 336,197-row diff, which missed
  one refresh, during random jumps.
- A few frames per run arrived late without our drawing causing it. An almost empty
  window showed the same, so I put that down to macOS.
- Random jumps show about 1 row in 6 before its colors arrive. Normal scrolling
  shows almost none.
- One 197,531-character line caused a 30 to 40 ms stall, so lines are now cut at
  2,000 characters.

## 2. Comments and READMEs

109 real documents parsed in about 40 ms with no unknown HTML. I compared the first
screen of 52 of them (12 READMEs, 40 comments) with Chromium. Structure, colors and
wrapping matched. Links, expanding sections and selecting across blocks work.

Drawing block by block instead of whole comments cut the slowest frame from 38 ms to
about 15 ms. At a fast scroll, fewer than 1 frame in 100 still takes over 8.3 ms.

Left for the real renderer:

- **Selection is lost when its start scrolls far off screen.** Solved in Stage 1, see `docs/gpui-notes.md`.
- Mermaid shows as source. No math or video turned up in the documents I looked at.
- Images floated to the right stack instead. Superscript is not smaller.
- Inline code is slightly too large, nested bullets all look alike, and alert icons
  are stand-ins.
- GPUI ignores text alignment when it works out click positions. Centering the
  element instead of the text avoids it.

## 3. Login

| Check | Result | Source |
|---|---|---|
| `gh` login reads notifications | Works | Tested |
| `gh` login in an organization that blocks apps | Should work: GitHub exempts its own apps | Docs only |
| Classic token in such an organization | Allowed unless the organization turns those off | Docs only |
| Oxel's own login reads notifications | Works, HTTP 200 | Tested |
| Oxel's tokens | Last 8 hours and come with a refresh token | Tested |
| Oxel reads private repos in `mixVITeam` | Works. Either it doesn't restrict apps, or access was granted at sign-in | Tested |
| Renewing without a client secret | Works. The old token stops working at once | Tested |
| Oxel reads 30 well-known public repos | All 30 through REST, 29 through GraphQL | Tested |
| Oxel in an organization that blocks it | Not seen yet | Open |

Oxel is registered as an OAuth App. Its Client ID is `Ov23liHAlVrrrbfTHUoZ`, which is
public. The test scripts are `spikes/login_check.py` and `spikes/login_check2.py`.

- The one GraphQL failure, `pytorch/pytorch`, is an error on GitHub's side when
  listing its oldest PRs. The `gh` login gets it too, and newest-first works.
- I can't tell which of the 30 organizations restrict apps, so this shows that public
  browsing works, not that a block never matters.
- Not tested: writing, such as commenting, in an organization that restricts apps.

## 4. Memory

| What is open | Memory |
|---|---|
| Native, all 109 documents, just opened | 31 MB |
| Native, scrolled through once | 228 to 240 MB |
| Native, scrolled through six times | 266 MB, level from the third pass |
| Native, same without images, six times | 104 MB |
| Chromium, the same 109 documents, scrolled through once | 505 MB |
| Chromium, one github.com tab | 531 MB |
| Chromium, ten github.com tabs | 1,668 MB |

- **The 250 MB target is missed by 16 MB in the worst case.** Images cause it, not text.
- The first version used 427 MB. Shrinking images to display size and dropping unused
  ones made the difference. GPUI otherwise keeps every image, and its SVG support
  loads every system font.
- CPU when idle: 0.2% or less native, 4.3% for the ten Chromium tabs.
- The github.com rows are not like for like. Those pages carry the whole site, while
  the prototype draws only comments. The 109-document rows are the fair comparison.
- Chromium ran without a visible window and signed out. Chrome is not installed here.
