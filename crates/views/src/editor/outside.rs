//! The text in the user's own editor: Cmd-Shift-E writes it to a file, and what is saved there comes back when Oxel is
//! in front again. Nothing watches the file meanwhile.

use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};

use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Button, ButtonVariants, Octicon, color, octicon};

use super::MarkdownEditor;
use crate::{
    bits::{hstack, vstack},
    hub,
    local::util::open_in_editor,
};

pub(super) struct Outside {
    file: PathBuf,
    /// What the file said when it was last read or written.
    seen: String,
    problem: Option<String>,
    _back: Subscription,
}

impl Drop for Outside {
    fn drop(&mut self) {
        if self.problem.is_none() {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}

/// A new file that only the user can read. On a Mac the folder is theirs alone, and macOS empties it in time.
fn write(text: &str) -> io::Result<PathBuf> {
    let file = tempfile::Builder::new().prefix("oxel-").suffix(".md").tempfile()?;
    file.as_file().write_all(text.as_bytes())?;
    file.into_temp_path().keep().map_err(|e| e.error)
}

/// The text in the file. Editors end it with a line break, which nobody typed.
fn read(file: &Path, seen: &str) -> io::Result<String> {
    let text = std::fs::read_to_string(file)?.replace("\r\n", "\n");
    Ok(match text.strip_suffix('\n') {
        Some(rest) if !seen.ends_with('\n') => rest.into(),
        _ => text,
    })
}

impl MarkdownEditor {
    pub(super) fn go_outside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = hub(cx).read(cx).settings.git.editor.clone();
        self.hand_out(|file| open_in_editor(&editor, file, None), window, cx);
    }

    fn hand_out(
        &mut self,
        open: impl FnOnce(&Path) -> Result<(), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(outside) = &mut self.outside {
            outside.problem = open(&outside.file).err();
            return cx.notify();
        }
        self.show_text(window, cx);
        let seen = self.value(cx).to_string();
        let file = match write(&seen) {
            Ok(file) => file,
            Err(e) => return self.note(format!("Couldn't write a file for your editor: {e}"), cx),
        };
        if let Err(e) = open(&file) {
            let _ = std::fs::remove_file(&file);
            return self.note(e, cx);
        }
        let back = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.take_back(window, cx);
            }
        });
        self.outside = Some(Outside { file, seen, problem: None, _back: back });
        cx.notify();
    }

    /// Puts what was saved into the field, which stays covered.
    fn take_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(outside) = &mut self.outside else { return };
        match read(&outside.file, &outside.seen) {
            Ok(text) if text != outside.seen => {
                outside.seen.clone_from(&text);
                outside.problem = None;
                self.change_quietly(text, window, cx);
            }
            Ok(_) => {}
            Err(e) => {
                outside.problem = Some(format!("Couldn't read the file: {e}. The text is as it was before."));
                cx.notify();
            }
        }
    }

    fn come_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.take_back(window, cx);
        // A file that can't be read may still hold words, so it stays.
        if let Some(outside) = self.outside.take()
            && outside.problem.is_none()
        {
            let _ = std::fs::remove_file(&outside.file);
        }
        self.focus(window, cx);
        cx.notify();
    }

    /// Covers the field, so that the text can't change in two places.
    pub(super) fn outside_body(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let outside = self.outside.as_ref()?;
        let p = cx.palette();
        let text = match outside.seen.trim().is_empty() {
            true => "Nothing written yet".to_string(),
            false => crate::bits::one_line(&outside.seen[..outside.seen.floor_char_boundary(300)]),
        };
        let buttons = hstack(8.)
            .child(
                Button::new("outside-back")
                    .primary()
                    .small()
                    .label("Write here again")
                    .on_click(cx.listener(|this, _, window, cx| this.come_back(window, cx))),
            )
            .child(
                Button::new("outside-again")
                    .small()
                    .label("Show the editor")
                    .on_click(cx.listener(|this, _, window, cx| this.go_outside(window, cx))),
            );
        let body = vstack(8.)
            .w_full()
            .min_h(px(96.))
            .p(px(16.))
            .child(
                hstack(8.)
                    .child(octicon(Octicon::Pencil, p.fg_muted).size(px(16.)))
                    .child("This text is open in your editor. What you save there comes back when you return to Oxel."),
            )
            .child(div().w_full().min_w_0().truncate().text_color(color(p.fg_muted)).child(text))
            .children(outside.problem.clone().map(|text| div().text_color(color(p.fg_danger)).child(text)))
            .child(buttons);
        Some(body.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;
    use crate::editor::files::tests::editor;

    #[test]
    fn the_line_break_of_an_editor_isnt_part_of_the_text() {
        let file = write("a").unwrap();
        std::fs::write(&file, "a\r\nb\n").unwrap();
        assert_eq!(read(&file, "a").unwrap(), "a\nb");
        assert_eq!(read(&file, "a\n").unwrap(), "a\nb\n");
        std::fs::remove_file(&file).unwrap();
        assert!(read(&file, "a").is_err());
    }

    #[gpui_kit::test]
    fn saved_text_comes_back_and_the_file_goes(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let window = editor(dir.path(), cx);
        cx.executor().allow_parking();
        let mut file = PathBuf::new();
        window
            .update(cx, |editor, window, cx| {
                editor.set_value("before", window, cx);
                editor.hand_out(
                    |path| {
                        file = path.into();
                        Ok(())
                    },
                    window,
                    cx,
                );
                assert_eq!(std::fs::read_to_string(&file).unwrap(), "before");
                std::fs::write(&file, "after\n").unwrap();
                editor.take_back(window, cx);
                assert_eq!(editor.value(cx).as_ref(), "after");
                assert!(editor.outside.is_some(), "it can be saved again");
                std::fs::write(&file, "twice\n").unwrap();
                editor.come_back(window, cx);
                assert_eq!(editor.value(cx).as_ref(), "twice");
                assert!(editor.outside.is_none() && !file.exists());
                // An editor that doesn't start changes nothing.
                editor.hand_out(|_| Err("no such editor".into()), window, cx);
                assert!(editor.outside.is_none());
            })
            .unwrap();
    }
}
