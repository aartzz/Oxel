//! History and blame from the working copy.

use super::{
    LocalPage, LocalTab,
    find::{Query, Results, status},
    util::{ago_unix, describe_git_error},
};
use crate::{
    bits::{hstack, icon_button, strong, vstack},
    releases::{Field, ask_for},
};
use git::{BlameLine, GitError, Repo, SearchEnd};
use gpui_kit::{prelude::*, *};
use std::{
    path::{Component, Path},
    sync::Arc,
};
use ui::{ActiveLook, Button, ButtonVariants, Octicon, Scrollbar, Spinner, color};

type Lines = (usize, usize);

pub(super) struct FileView {
    path: String,
    lines: Option<Lines>,
    anchor: Option<usize>,
    pub blame: bool,
    rows: Option<Result<Vec<BlameLine>, String>>,
    scroll: UniformListScrollHandle,
    seq: u64,
    chosen: Option<String>,
    pub results: Results,
}

fn asked_path(root: &Path, path: &str) -> bool {
    let name = Path::new(path);
    !path.contains(['\0', '\n', '\r'])
        && !name.is_absolute()
        && !name.components().any(|c| c == Component::ParentDir)
        && root.join(name).is_file()
}

fn selection(anchor: usize, line: usize) -> Lines {
    (anchor.min(line), anchor.max(line))
}

fn history_label((a, b): Lines) -> String {
    if a == b { format!("History of line {a}") } else { format!("History of lines {a} to {b}") }
}

fn group_start(rows: &[BlameLine], i: usize) -> bool {
    i == 0 || rows[i - 1].oid != rows[i].oid
}

impl LocalPage {
    pub(super) fn ask_file(&self, window: &mut Window, cx: &mut Context<Self>) {
        let root = self.path.clone();
        let page = cx.weak_entity();
        ask_for(
            "File history",
            "Open",
            vec![Field { label: "File", hint: "src/main.rs", value: String::new() }],
            move |values, cx| {
                let path = &values[0];
                if !asked_path(&root, path) {
                    return Some("There is no such file here.");
                }
                let _ = page.update(cx, |this, cx| this.show_file(path.clone(), false, None, None, cx));
                None
            },
            window,
            cx,
        );
    }

    pub(super) fn open_file_history(&mut self, path: String, blame: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.set_tab(LocalTab::History, window, cx);
        self.show_file(path, blame, None, None, cx);
    }

    fn show_file(
        &mut self,
        path: String,
        blame: bool,
        lines: Option<Lines>,
        chosen: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.history.find = None;
        self.clear_find_results(cx);
        self.history.file = Some(FileView {
            path,
            lines,
            anchor: None,
            blame,
            rows: None,
            scroll: UniformListScrollHandle::new(),
            seq: 0,
            chosen,
            results: Results::default(),
        });
        self.reload_history(cx);
    }

    pub(super) fn reload_file(&mut self, repo: Arc<Repo>, cx: &mut Context<Self>) {
        let selected = self.selected_oid();
        let Some(file) = &mut self.history.file else { return };
        let path = file.path.clone();
        if !file.blame {
            let query = Query::File(path, file.lines);
            let chosen = file.chosen.take().or(selected);
            self.start_log(repo, query, chosen, cx);
            return;
        }
        self.history.loaded_once = true;
        self.history.has_more = false;
        self.history.loading = false;
        file.rows = None;
        let seq = self.history.seq;
        file.seq = seq;
        cx.notify();
        let work = cx.background_spawn(async move { repo.blame_here(&path) });
        cx.spawn(async move |this, cx| {
            let rows = work.await.map_err(|e| match e {
                GitError::InvalidInput(message) => message,
                err => describe_git_error(&err).0,
            });
            let _ = this.update(cx, |this, cx| {
                if let Some(file) = &mut this.history.file
                    && file.seq == seq
                {
                    file.rows = Some(rows);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

impl FileView {
    pub(super) fn render(&self, cx: &Context<LocalPage>) -> impl IntoElement {
        let p = cx.palette();
        let bar = hstack(8.)
            .w_full()
            .child(div().flex_1().min_w_0().truncate().child(strong(self.path.clone())))
            .children([(false, "History"), (true, "Blame")].map(|(blame, label)| {
                let path = self.path.clone();
                let active = self.blame == blame;
                Button::new(label).small().label(label).when(active, |b| b.primary()).on_click(cx.listener(
                    move |this, _, window, cx| {
                        if !active {
                            this.open_file_history(path.clone(), blame, window, cx)
                        }
                    },
                ))
            }))
            .when_some(self.lines, |bar, (a, b)| {
                let path = self.path.clone();
                let bar = bar.child(if a == b { format!("Line {a}") } else { format!("Lines {a} to {b}") }).child(
                    icon_button("file-all", Octicon::X, "All lines", p).on_click(cx.listener(
                        move |this, _, window, cx| {
                            if let Some(file) = &mut this.history.file
                                && file.blame
                            {
                                file.lines = None;
                                file.anchor = None;
                                cx.notify();
                            } else {
                                this.open_file_history(path.clone(), false, window, cx)
                            }
                        },
                    )),
                );
                let path = self.path.clone();
                bar.when(self.blame, |bar| {
                    bar.child(Button::new("line-history").small().label(history_label((a, b))).on_click(
                        cx.listener(move |this, _, _, cx| this.show_file(path.clone(), false, Some((a, b)), None, cx)),
                    ))
                })
            })
            .when(self.results.running.is_some(), |bar| {
                bar.child(
                    Button::new("file-stop")
                        .small()
                        .label("Stop")
                        .on_click(cx.listener(|this, _, _, cx| this.stop_find(cx))),
                )
            })
            .child(
                Button::new("file-close")
                    .small()
                    .label("Close")
                    .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
            );
        vstack(6.).w_full().child(bar).when(!self.blame, |d| {
            let end = self.results.end.as_ref();
            let message = if matches!(end, Some(Ok(SearchEnd::Limit))) {
                "The first 500 commits are shown.".into()
            } else {
                status(self.results.found, end)
            };
            d.child(
                div()
                    .text_size(px(12.))
                    .text_color(color(if matches!(end, Some(Err(_))) { p.fg_danger } else { p.fg_muted }))
                    .child(message),
            )
        })
    }

    pub(super) fn render_blame(&self, cx: &mut Context<LocalPage>) -> AnyElement {
        let center = vstack(8.).flex_1().items_center().justify_center();
        let rows = match &self.rows {
            None => return center.child(Spinner::new()).into_any_element(),
            Some(Err(message)) => return center.child(message.clone()).into_any_element(),
            Some(Ok(rows)) => rows,
        };
        let list = uniform_list(
            "file-blame",
            rows.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                let Some(file) = &this.history.file else { return vec![] };
                let Some(Ok(rows)) = &file.rows else { return vec![] };
                range
                    .filter_map(|i| rows.get(i).map(|line| file.row(line, i, group_start(rows, i), cx)))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full();
        div().relative().flex_1().min_h_0().child(list).child(Scrollbar::vertical(&self.scroll)).into_any_element()
    }

    fn row(&self, line: &BlameLine, i: usize, first: bool, cx: &Context<LocalPage>) -> AnyElement {
        let p = cx.palette();
        let n = line.line;
        let selected = self.lines.is_some_and(|(a, b)| (a..=b).contains(&n));
        let meta = hstack(5.).w(px(300.)).flex_none().text_color(color(p.fg_muted));
        let meta = if line.committed {
            let oid = line.oid.clone();
            let path = self.path.clone();
            meta.id(("blame-commit", i))
                .role(Role::Button)
                .aria_label(format!("Show commit {}", line.subject))
                .cursor_pointer()
                .on_click(
                    cx.listener(move |this, _, _, cx| this.show_file(path.clone(), false, None, Some(oid.clone()), cx)),
                )
                .when(first, |d| {
                    d.child(div().flex_1().min_w_0().truncate().child(line.subject.clone()))
                        .child(div().w(px(80.)).truncate().child(line.author.clone()))
                        .child(ago_unix(line.time))
                })
                .into_any_element()
        } else {
            meta.when(first, |d| d.text_color(color(p.fg_attention)).child("Not committed yet")).into_any_element()
        };
        hstack(10.)
            .w_full()
            .h(px(26.))
            .px(px(12.))
            .font_family(cx.look().code_font.clone())
            .text_size(px(12.))
            .whitespace_nowrap()
            .when(first && i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
            .when(selected, |d| d.bg(color(p.bg_accent_muted)))
            .child(meta)
            .child(
                div()
                    .id(("blame-line", i))
                    .role(Role::Button)
                    .aria_label(format!("Select line {n}"))
                    .aria_selected(selected)
                    .cursor_pointer()
                    .w(px(54.))
                    .flex_none()
                    .text_right()
                    .text_color(color(p.fg_muted))
                    .child(n.to_string())
                    .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                        if let Some(file) = &mut this.history.file {
                            if !e.modifiers().shift {
                                file.anchor = Some(n)
                            }
                            file.lines = Some(selection(*file.anchor.get_or_insert(n), n));
                            cx.notify();
                        }
                    })),
            )
            .child(div().flex_1().min_w_0().overflow_hidden().child(line.text.clone()))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{BlameLine, asked_path, group_start, history_label, selection};
    #[test]
    fn groups() {
        let rows = ["a", "a", "b", "a"].map(|id| BlameLine {
            oid: id.into(),
            author: String::new(),
            subject: String::new(),
            committed: true,
            time: 0,
            line: 1,
            text: String::new(),
        });
        assert_eq!([0, 1, 2, 3].map(|i| group_start(&rows, i)), [true, false, true, true]);
    }
    #[test]
    fn lines() {
        assert_eq!(selection(3, 9), (3, 9));
        assert_eq!(selection(9, 3), (3, 9));
        assert_eq!(history_label((3, 3)), "History of line 3");
        assert_eq!(history_label((3, 9)), "History of lines 3 to 9");
    }
    #[test]
    fn paths() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("file"), "").unwrap();
        assert!(asked_path(root, "file"));
        for path in [".", "missing", "../file", "sub/../file", root.join("file").to_str().unwrap()] {
            assert!(!asked_path(root, path))
        }
    }
}
