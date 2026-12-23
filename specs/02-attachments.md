# 02 Images in comments

**Status:** not started · **Track:** A · **Size:** one session · **Needs:** 01

## Goal

Paste a screenshot, or drag a picture or a video into a comment, and it's uploaded as on github.com.

## Today

`crates/views/src/editor.rs` (`MarkdownEditor`) has a toolbar and completions but takes no files. `PLAN.md` called this
"no documented API". `gh` 2.106.0 can do it.

## What GitHub answers

- `--attach '<file>#<alt text>'`, repeated, on `gh issue comment`, `gh issue create`, `gh issue edit`, `gh pr comment`,
  `gh pr create`, `gh pr edit`. The text goes in through `--body-file -`.
- A reference in the text such as `![alt](./login.png)` is replaced by the uploaded address. Files without a
  reference are added at the end.
- Images: png, jpg, jpeg, gif, webp, svg, up to 10 MB. Videos: mp4, mov, webm, up to 100 MB. At most 50 files.
- It needs write access to the repository. With less, GitHub answers 404.
- An upload can't be undone, even if the comment fails afterwards.
- The commands print the address of the comment, issue or pull request on stdout.

## Build

1. **In the editor:** paste an image from the clipboard, paste or drop files, and a paperclip button with a file dialog.
   Files are copied to `OXEL_HOME/attachments/<id>/` at once, because a pasted image has no file and a dropped one may
   move. The text gets `![name](oxel-attachment:<id>/name.png)`, and the row below the field shows small previews with a
   name, the size, an alt text field and a remove button.
2. **Drafts** keep their attachments. Remove the folder only when GitHub has accepted the change or the user threw the text away.
   At launch, remove those that **neither a draft nor a waiting change in the outbox** names. Test that with a comment that was
   queued offline. Drafts of comments come with spec 11: until then an unsent text keeps its files as long as the page is open.
3. **Sending:** `Edit::Comment`, `Edit::ChangeComment` for a description, `CreateIssue` and `CreatePull` get
   `attachments: Vec<Attachment>` (with `#[serde(default)]`, since old outbox entries exist). Without attachments
   nothing changes. With some, `send` writes the text with `./name.png` references and calls gh through `crates/gh`. Read
   the number or the comment's id from the printed address.
4. **The optimistic comment** shows the local file: let `images.rs` accept `oxel-attachment:` addresses.
5. **Where gh has no command** (changing an existing comment, review comments, discussions, gists, releases): the paste is
   refused with a short note that offers to open the page on github.com. The button is greyed out with the same words.
   For a new text of a comment that is the user's last one, `gh issue comment --edit-last --attach` works. Leave it out.
6. Without gh, the paperclip explains what's missing (the text from spec 01).

## Edge cases

- Too big, wrong type, no write access: say so when the file is added, not when sending. Write access comes from
  `permissions` in the saved repository.
- Two files with the same name get `-2`. Names keep only letters, digits, `.`, `-` and `_`.
- Alt text is escaped as gh does it: `\`, `[`, `]`, and line breaks to spaces. A `#` in the file's name would split it from
  the alt text, which the cleaned names prevent.
- Not `repeatable`: after an uncertain answer, look for the comment as `recover_created` does, and never upload twice.
- Large screenshots (Retina) are sent as they are. Offer "Half size" in the row, off by default.

## Tests

With the fake gh of spec 01: it checks the arguments, stores the text and the files in the demo GitHub, and prints an
address. One test each for a comment, a new issue, a refused upload, and a crash between upload and answer.

## Done when

Pasting a screenshot into a comment on the demo shows it at once, also after a restart before it was sent. The sent
comment shows the uploaded one. All six places in step 3 work, the others say why not.
