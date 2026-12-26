//! Dropping a branch on another, in the graph or in the list: asks whether to merge or to rebase.

use super::{BusyOp, LocalPage};
use crate::bits::vstack;
use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Button, Tooltip, WindowExt, color};

pub(super) fn branch_name(b: &git::Branch) -> String {
    match &b.remote {
        Some(remote) => format!("{remote}/{}", b.name),
        None => b.name.clone(),
    }
}

/// The name that git can't take for another one.
pub(super) fn full_name(b: &git::Branch) -> String {
    format!("refs/{}/{}", if b.remote.is_none() { "heads" } else { "remotes" }, branch_name(b))
}

#[derive(Clone)]
struct Side {
    name: String,
    local: bool,
    current: bool,
    upstream: bool,
}

impl Side {
    /// A local branch can be called like a remote one.
    fn full(&self) -> String {
        format!("refs/{}/{}", if self.local { "heads" } else { "remotes" }, self.name)
    }
}

impl From<&git::Branch> for Side {
    fn from(b: &git::Branch) -> Self {
        Self { name: branch_name(b), local: b.remote.is_none(), current: b.is_head, upstream: b.upstream.is_some() }
    }
}

impl Render for Side {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        div()
            .px(px(10.))
            .py(px(5.))
            .rounded(px(6.))
            .bg(color(p.bg_default))
            .border_1()
            .border_color(color(p.border_default))
            .text_color(color(p.fg_default))
            .child(self.name.clone())
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Action {
    Merge,
    Rebase,
}

fn offers(a: &Side, b: &Side) -> Vec<Action> {
    if a.name == b.name {
        return vec![];
    }
    [b.local.then_some(Action::Merge), a.local.then_some(Action::Rebase)].into_iter().flatten().collect()
}

fn short(name: &str) -> String {
    let n = name.chars().count();
    if n <= 40 {
        return name.to_owned();
    }
    name.chars().take(20).chain(['…']).chain(name.chars().skip(n - 19)).collect()
}

fn button(id: &'static str, button: Button) -> Div {
    let row = div().w_full();
    #[cfg(test)]
    let row = row.debug_selector(move || id.to_string());
    #[cfg(not(test))]
    let _ = id;
    row.child(button.w_full())
}

impl LocalPage {
    pub(super) fn branch_drag(row: Stateful<Div>, branch: &git::Branch, cx: &Context<Self>) -> Stateful<Div> {
        let target = Side::from(branch);
        let accent = color(cx.palette().border_accent_emphasis);
        #[cfg(test)]
        let row = {
            let name = target.name.clone();
            row.debug_selector(move || format!("drag-{name}"))
        };
        row.cursor_grab()
            .on_drag(target.clone(), |d, _, _, cx| cx.new(|_| d.clone()))
            .drag_over::<Side>(move |s, _, _, _| s.border_1().border_color(accent))
            .on_drop(cx.listener(move |this, source: &Side, window, cx| this.drop_branch(source, &target, window, cx)))
    }

    fn blocked_drop(&self, window: &mut Window, cx: &mut App) -> bool {
        let blocked = self.busy.is_some() || self.operation.is_some();
        if blocked {
            window.push_notification(ui::Notification::info("Finish or abort what is under way first."), cx);
        }
        blocked
    }

    fn drop_branch(&self, a: &Side, b: &Side, window: &mut Window, cx: &mut Context<Self>) {
        if a.name == b.name || self.blocked_drop(window, cx) {
            return;
        }
        let choices = offers(a, b);
        if choices.is_empty() {
            window.push_notification(ui::Notification::info("Both are branches on a remote. Check one out first."), cx);
            return;
        }
        let (a, b) = (a.clone(), b.clone());
        let page = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let (x, y) = (short(&a.name), short(&b.name));
            let title = format!("{} onto {}", a.name, b.name);
            let mut body = vstack(12.);
            for &action in &choices {
                let (id, label, full, mut why, moving) = match action {
                    Action::Merge => (
                        "drop-merge",
                        format!("Merge {x} into {y}"),
                        format!("Merge {} into {}", a.name, b.name),
                        format!("{x} stays as it is. {y} gets its commits."),
                        &b,
                    ),
                    Action::Rebase => (
                        "drop-rebase",
                        format!("Rebase {x} onto {y}"),
                        format!("Rebase {} onto {}", a.name, b.name),
                        format!("The commits of {x} are made anew on top of {y}. {y} stays as it is."),
                        &a,
                    ),
                };
                if action == Action::Rebase && a.upstream {
                    why.push_str(&format!(" {x} was pushed already, so it needs a force push afterwards."));
                }
                if !moving.current {
                    why.push_str(&format!("\nOxel switches to {} first and stays there.", short(&moving.name)));
                }
                let (page, from, into) = (page.clone(), a.clone(), b.clone());
                let choose = Button::new(id).label(label).tooltip(full).on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    let _ = page.update(cx, |page, cx| {
                        if page.blocked_drop(window, cx) {
                            return;
                        }
                        let (a, b) = (from.clone(), into.clone());
                        page.run_mutation(
                            BusyOp::Branch,
                            true,
                            move |repo| match action {
                                Action::Merge => repo.merge_into(&a.full(), &b.name),
                                Action::Rebase => repo.rebase_branch(&a.name, &b.full()),
                            },
                            cx,
                        );
                    });
                });
                body = body.child(
                    vstack(4.)
                        .child(button(id, choose))
                        .child(div().text_size(px(13.)).text_color(color(cx.palette().fg_muted)).child(why)),
                );
            }
            dialog
                .w(px(660.))
                .title(
                    div()
                        .id("drop-title")
                        .child(format!("{x} onto {y}"))
                        .tooltip(move |w, cx| Tooltip::new(title.clone()).build(w, cx)),
                )
                .child(body.child(button(
                    "drop-cancel",
                    Button::new("drop-cancel").label("Cancel").on_click(|_, w, cx| w.close_dialog(cx)),
                )))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Action::*, LocalPage, Side, offers};
    use gpui_kit::{AppContext, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext, component::Root};
    use ui::WindowExt;

    fn side(name: &str, local: bool) -> Side {
        Side { name: name.into(), local, current: false, upstream: false }
    }

    #[test]
    fn all_pairs() {
        let pair = |a, b| offers(&side("a", a), &side("b", b));
        assert_eq!(pair(true, true), [Merge, Rebase]);
        assert_eq!(pair(false, true), [Merge]);
        assert_eq!(pair(true, false), [Rebase]);
        assert!(pair(false, false).is_empty());
        assert!(offers(&side("a", true), &side("a", true)).is_empty());
    }

    #[gpui_kit::test]
    fn cancel_then_merge(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        crate::code::testing::install(dir.path(), cx);
        let path = dir.path().join("clone");
        std::fs::create_dir(&path).unwrap();
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .current_dir(&path)
                .args(["-c", "user.name=Test", "-c", "user.email=test@example.org", "-c", "commit.gpgsign=false"])
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            out.stdout
        };
        git(&["init", "-b", "main"]);
        git(&["commit", "--allow-empty", "-m", "one"]);
        git(&["branch", "base"]);
        git(&["commit", "--allow-empty", "-m", "two"]);
        let before = git(&["rev-parse", "base"]);
        cx.executor().allow_parking();
        let mut view = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let page = cx.new(|cx| LocalPage::new(path.clone(), window, cx));
            view = Some(page.clone());
            Root::new(page, window, cx)
        });
        let page = view.unwrap();
        for id in ["drop-cancel", "drop-merge"] {
            for _ in 0..500 {
                cx.run_until_parked();
                if cx.update(|_, cx| page.read(cx).branches.len() == 2) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            cx.update(|window, cx| {
                page.update(cx, |page, cx| {
                    assert_eq!(page.branches.len(), 2);
                    page.set_tab(super::super::LocalTab::Branches, window, cx);
                });
                window.draw(cx).clear(cx);
            });
            let start = cx.debug_bounds("drag-main").unwrap().center();
            let end = cx.debug_bounds("drag-base").unwrap().center();
            let button = MouseButton::Left;
            let modifiers = Modifiers::default();
            cx.simulate_event(MouseDownEvent {
                position: start,
                button,
                modifiers,
                click_count: 1,
                first_mouse: false,
            });
            cx.simulate_mouse_move(end, button, modifiers);
            cx.run_until_parked();
            cx.simulate_mouse_move(end, button, modifiers);
            cx.simulate_event(MouseUpEvent { position: end, button, modifiers, click_count: 1 });
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let position = cx.debug_bounds(id).unwrap().center();
            cx.simulate_click(position, Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| assert!(!window.has_active_dialog(cx)));
            if id == "drop-cancel" {
                assert!(cx.update(|_, cx| page.read(cx).busy.is_none()));
                assert_eq!(git(&["rev-parse", "base"]), before);
            }
        }
        for _ in 0..500 {
            cx.run_until_parked();
            if cx.update(|_, cx| page.read(cx).busy.is_none()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(git(&["rev-parse", "base"]), git(&["rev-parse", "main"]));
        assert_eq!(git(&["branch", "--show-current"]), b"base\n");
    }
}
