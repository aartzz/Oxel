//! What a file's page does with lines: jump to one, and the menu at the line numbers.

use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Input, InputEvent, InputState, Octicon, PopupMenu, Small, color, menu_item};

use super::file::FileView;
use crate::{Route, bits::hstack, create, hub};

/// Lines as people write them: `12`, `12-20`, or `L12-L20` from the end of an address.
pub(super) fn parse_lines(typed: &str) -> Option<(usize, usize)> {
    let number = |text: &str| {
        let text = text.trim().trim_start_matches('#').trim_start_matches(['L', 'l']);
        text.parse::<usize>().ok().filter(|n| *n > 0)
    };
    let (from, to) = match typed.split_once(['-', ':']) {
        Some((from, to)) => (number(from)?, number(to)?),
        None => (number(typed)?, number(typed)?),
    };
    Some((from.min(to), from.max(to)))
}

impl FileView {
    pub fn open_jump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lines.is_empty() {
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Line, or 12-20"));
        cx.subscribe_in(&input, window, |this, input, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. })
                && let Some(lines) = parse_lines(&input.read(cx).value())
            {
                this.jump_to(lines, cx);
            }
        })
        .detach();
        input.read(cx).focus_handle(cx).focus(window, cx);
        self.jump = Some(input);
        cx.notify();
    }

    pub(super) fn jump_to(&mut self, (from, to): (usize, usize), cx: &mut Context<Self>) {
        let last = self.lines.len().max(1);
        let (from, to) = (from.min(last), to.min(last));
        self.selection = Some((from, to));
        self.preview_mode = false;
        self.jump = None;
        self.scroll.scroll_to_item(from - 1, ScrollStrategy::Center);
        cx.notify();
    }

    pub(super) fn jump_bar(&self, input: &Entity<InputState>, cx: &App) -> Div {
        let p = cx.palette();
        let typed = input.read(cx).value();
        let wrong = !typed.is_empty() && parse_lines(&typed).is_none();
        let says = match self.lines.len() {
            _ if wrong => "Type a line such as 12, or lines such as 12-20".to_string(),
            1 => "This file has 1 line".into(),
            n => format!("This file has {n} lines"),
        };
        hstack(8.)
            .flex_none()
            .px(px(12.))
            .py(px(6.))
            .bg(color(p.bg_muted))
            .border_b_1()
            .border_color(color(p.border_default))
            .child(div().w(px(260.)).child(Input::new(input).aria_label("Go to line").small()))
            .child(div().text_size(px(12.)).text_color(color(if wrong { p.fg_danger } else { p.fg_muted })).child(says))
    }

    /// A line outside of the chosen ones becomes the chosen one.
    fn choose_for_menu(&mut self, line: usize, cx: &mut Context<Self>) {
        if self.selection.is_none_or(|(from, to)| line < from || line > to) {
            self.selection = Some((line, line));
            cx.notify();
        }
    }

    /// The menu of a line's number.
    pub(super) fn line_menu(&mut self, line: usize, menu: PopupMenu, cx: &mut Context<Self>) -> PopupMenu {
        self.choose_for_menu(line, cx);
        let one = self.selection.is_none_or(|(from, to)| from == to);
        let (account, repo, link) = (self.account, self.repo.clone(), self.permalink());
        let text = self.selected_text().unwrap_or_default();
        let blame = Route::Blame { repo: repo.clone(), rev: self.rev.clone(), path: self.path.clone() };
        let copy = |name: &'static str, icon, text: String| {
            menu_item(name, icon)
                .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())))
        };
        let open = move |route: Route, cx: &mut App| {
            hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, false, cx));
        };
        menu.item(copy(if one { "Copy line" } else { "Copy lines" }, Octicon::Copy, text))
            .item(copy("Copy permalink", Octicon::Link, link.clone()))
            .separator()
            .item(menu_item("View git blame", Octicon::GitCommit).on_click(move |_, _, cx| open(blame.clone(), cx)))
            .item(menu_item("Reference in new issue", Octicon::IssueOpened).on_click(move |_, _, cx| {
                create::add_to_issue_draft(account, &repo, &link, cx);
                open(Route::NewIssue(repo.clone()), cx);
            }))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use std::rc::Rc;

    use super::{super::testing, *};

    #[test]
    fn lines_are_read_as_people_write_them() {
        for (typed, lines) in [
            ("12", Some((12, 12))),
            (" L7 ", Some((7, 7))),
            ("20-12", Some((12, 20))),
            ("#L3-L9", Some((3, 9))),
            ("0", None),
            ("4-", None),
            ("main", None),
        ] {
            assert_eq!(parse_lines(typed), lines, "{typed}");
        }
    }

    const SHA: &str = "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2";

    fn file(dir: &std::path::Path, cx: &mut TestAppContext) -> WindowHandle<FileView> {
        testing::install(dir, cx);
        cx.update(|cx| {
            let key = sync::code::blob_raw("acme/rocket", "main", "src/a.rs").key();
            hub(cx).read(cx).store.save_page(1, &key, "one\n\ttwo\nthree\nfour", None, None).unwrap();
        });
        cx.add_window(|window, cx| {
            let (repo, rev, path) = ("acme/rocket".into(), "main".into(), "src/a.rs".into());
            let mut view = FileView::new(1, repo, rev, path, None, None, Rc::new(|_, _, _| {}), window, cx);
            view.set_commit_sha(SHA.into());
            view
        })
    }

    #[gpui_kit::test]
    fn a_line_is_jumped_to_and_its_field_closes(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let window = file(dir.path(), cx);
        for (typed, lines) in [("2-3", (2, 3)), ("99", (4, 4))] {
            window.update(cx, |view, window, cx| view.open_jump(window, cx)).unwrap();
            cx.write_to_clipboard(ClipboardItem::new_string(typed.into()));
            cx.simulate_keystrokes(window.into(), "secondary-v enter");
            cx.run_until_parked();
            window
                .update(cx, |view, _, _| {
                    assert_eq!(view.selection, Some(lines));
                    assert!(view.jump.is_none());
                })
                .unwrap();
        }
        // Something that is no line leaves the field open.
        window.update(cx, |view, window, cx| view.open_jump(window, cx)).unwrap();
        cx.write_to_clipboard(ClipboardItem::new_string("main".into()));
        cx.simulate_keystrokes(window.into(), "secondary-v enter");
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                assert!(view.jump.is_some());
                assert_eq!(view.selection, Some((4, 4)));
                assert!(view.close_find(cx) && !view.close_find(cx));
            })
            .unwrap();
    }

    #[gpui_kit::test]
    fn chosen_lines_go_into_a_new_issue_as_a_permalink(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let window = file(dir.path(), cx);
        window
            .update(cx, |view, _, cx| {
                view.choose_for_menu(2, cx);
                assert_eq!(view.selected_text().as_deref(), Some("\ttwo"));
                view.selection = Some((2, 3));
                // One of the chosen lines keeps them all, another one is chosen alone.
                view.choose_for_menu(3, cx);
                assert_eq!(view.selected_text().as_deref(), Some("\ttwo\nthree"));
                let link = view.permalink();
                assert_eq!(link, format!("https://github.com/acme/rocket/blob/{SHA}/src/a.rs#L2-L3"));
                view.choose_for_menu(4, cx);
                assert_eq!(view.selection, Some((4, 4)));

                create::add_to_issue_draft(1, "acme/rocket", &link, cx);
                create::add_to_issue_draft(1, "acme/rocket", "two", cx);
                let draft: serde_json::Value =
                    hub(cx).read(cx).store.setting("new-issue:1:acme/rocket").unwrap().unwrap();
                assert_eq!(draft["body"], format!("{link}\n\ntwo\n"));
            })
            .unwrap();
    }
}
