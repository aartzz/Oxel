# 21 Wiki

**Status:** not started · **Track:** A · **Size:** one session · **Needs:** nothing

## Goal

Read and edit a repository's wiki natively.

## Today

There's no API. `crates/git` can clone, commit and push, and `crates/render` draws HTML that GitHub made from Markdown.

## How it works

- The wiki is a git repository: `https://github.com/{owner}/{repo}.wiki.git`, branch `master` as a rule. If nobody wrote a page yet, cloning fails with "not found", even when `has_wiki` is true.
- A page is a file. Its title is the name with `-` as spaces. `Home`, `_Sidebar` and `_Footer` are special, in the root or by folder. Pages can be `.md`, `.rst`, `.textile`, `.org`, `.asciidoc` and more.
- Links: `[[Page]]`, `[[Words|Page]]`, `[[image.png]]`, and ordinary relative ones.
- `POST /markdown` with `context` gives the HTML, without wiki links. Replace those first.

## Build

1. `crates/sync/src/wiki.rs`: a bare clone without history (`--bare --depth 1`) in `OXEL_HOME/wikis/{account}/{owner}/{repo}`. Git asks for the login through a credential helper that Oxel sets for this one command. The token must not
   end up in the address or in `.git/config`: see how the clone form does it. Fetch when the page opens, at most every five minutes.
2. Pages are saved in the store like others: key `wiki:{repo}:{page}`, with the commit. Views still read only the store.
3. **`Route::Wiki { repo, page, rev }`** at `/wiki`, `/wiki/{page}`, `/wiki/{page}/{sha}`, and **`Route::WikiHistory`** at `/wiki/{page}/_history`. The repository tab "Wiki" shows if `has_wiki`.
4. **The page:** title with "Edit" and "New page", who changed it last and when, the text in document size, `_Sidebar` or a list of pages with search on the right, `_Footer` below, contents of long pages.
5. Markdown through `POST /markdown`, saved by hash. Offline and for the first moment: a simple preview from `pulldown-cmark`. Other formats show their source with a link to github.com.
6. **History:** needs the full history, so fetch the rest (`--unshallow`) when it's opened. Compare two versions with `views::patch`. "Revert these changes" makes a commit.
7. **Editing:** title, text with the editor of spec 11, message. The clone has no working copy, so the commit is made from git objects (`hash-object`, `mktree`,
   `commit-tree`, `push`). If someone was faster: fetch, and if they changed other pages, make the commit again on top. If it's the same page, show both texts.
8. **Files:** paste an image, and it's committed to `images/`. That works here without gh.
9. "Clone wiki" opens the clone form.

## Edge cases

- Only people who may push can edit, unless the wiki is open to everybody. GitHub doesn't tell: try, and explain a refusal.
- A file name with `:` or a different case only: macOS can't hold both. Read from the git objects, not from a checkout. A bare clone is enough.
- 100 MB of images in a wiki: `--filter=blob:none`, and load pictures when shown.

## Done when

`testkit` serves a wiki from a local bare repository. Reading, editing, a conflict and an empty wiki have tests. A real public wiki was read and looks right.
