//! Git notes attached to a commit, shown below its message in History.

use git::Note;
use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, color};

use super::LocalPage;
use crate::bits::vstack;

#[derive(Default)]
pub(super) struct NotesState {
    oid: Option<String>,
    list: Vec<Note>,
    seq: u64,
}

impl NotesState {
    pub(super) fn clear(&mut self) {
        self.oid = None;
        self.list.clear();
        self.seq += 1;
    }
}

fn note_title(list: &str) -> String {
    if list == "commits" { "Note".into() } else { format!("Note in {list}") }
}

impl LocalPage {
    pub(super) fn load_commit_notes(&mut self, oid: String, cx: &mut Context<Self>) {
        self.history.notes.seq += 1;
        let seq = self.history.notes.seq;
        self.history.notes.oid = Some(oid.clone());
        self.history.notes.list.clear();
        let Some(repo) = self.repo.clone() else { return };

        let work = cx.background_spawn(async move { repo.notes(&oid) });
        cx.spawn(async move |this, cx| {
            let res = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.history.notes.seq != seq {
                    return;
                }
                if let Ok(notes) = res {
                    this.history.notes.list = notes;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn render_notes(&self, oid: &str, cx: &App) -> Vec<Div> {
        if self.history.notes.oid.as_deref() != Some(oid) || self.history.notes.list.is_empty() {
            return vec![];
        }
        let p = cx.palette();
        self.history
            .notes
            .list
            .iter()
            .map(|note| {
                vstack(4.)
                    .mt(px(6.))
                    .px(px(10.))
                    .py(px(8.))
                    .w_full()
                    .min_w_0()
                    .rounded(px(6.))
                    .bg(color(p.bg_default))
                    .border_1()
                    .border_color(color(p.border_muted))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(p.fg_muted))
                            .child(note_title(&note.list)),
                    )
                    .child(div().text_size(px(12.)).text_color(color(p.fg_default)).child(note.text.clone()))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn note_title_uses_plain_note_for_commits_list() {
        assert_eq!(note_title("commits"), "Note");
        assert_eq!(note_title("review"), "Note in review");
        assert_eq!(note_title("ci/build"), "Note in ci/build");
    }
}
