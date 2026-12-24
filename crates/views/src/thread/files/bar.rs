//! The toolbar above the Files changed tab.

use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Button, ButtonVariants, Octicon, color};

use crate::{
    bits::{counter, gutter, hstack, icon_button},
    hub,
    thread::ThreadPage,
};

/// Height of the bar above the files.
pub(super) const BAR: Pixels = px(48.);

impl ThreadPage {
    pub(super) fn files_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = cx.palette();
        let state = self.files.as_ref().expect("drawing files");
        let total = state.files.len();
        let viewed = state.files.iter().filter(|f| self.model.viewed.contains(&f.info.filename)).count();
        let drafts = state.drafts.len();
        let mode = |id: &'static str, split: bool, name: &'static str| {
            let on = state.split == split;
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(name)
                .aria_selected(on)
                .px(px(12.))
                .h(px(28.))
                .flex()
                .items_center()
                .rounded(px(5.))
                .text_size(px(12.))
                .cursor_pointer()
                .when(on, |d| d.bg(color(p.bg_default)).font_weight(FontWeight::SEMIBOLD))
                .when(!on, |d| d.text_color(color(p.fg_muted)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(state) = &mut this.files {
                        state.split = split;
                        let _ = hub(cx).read(cx).store.set_setting("split_diff", &split);
                    }
                    this.arrange_files(cx);
                }))
                .child(name)
        };
        hstack(12.)
            .absolute()
            .top(self.covered())
            .left_0()
            .right_0()
            .h(BAR)
            .bg(color(p.bg_default))
            .pl(gutter(window) - px(6.))
            .pr(gutter(window))
            .border_b_1()
            .border_color(color(p.border_default))
            .child(icon_button("tree", Octicon::SidebarCollapse, "Show or hide the file list", p).on_click(
                cx.listener(|this, _, _, cx| {
                    if let Some(state) = &mut this.files {
                        state.show_tree = !state.show_tree;
                        state.list.remeasure();
                    }
                    cx.notify();
                }),
            ))
            .child(div().text_color(color(p.fg_muted)).child(format!("{viewed} of {total} viewed")))
            .child(div().flex_1())
            .child(
                hstack(2.)
                    .p(px(2.))
                    .rounded(px(6.))
                    .bg(color(p.bg_neutral_muted))
                    .child(mode("unified", false, "Unified"))
                    .child(mode("split", true, "Split")),
            )
            .child(
                hstack(6.).children((drafts > 0).then(|| counter(drafts, p))).child(
                    Button::new("review-changes")
                        .primary()
                        .label("Review changes")
                        .on_click(cx.listener(|this, _, window, cx| this.toggle_review(window, cx))),
                ),
            )
    }
}
