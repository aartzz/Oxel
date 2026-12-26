//! The Commits tab.

use github::models::CommitItem;
use gpui_kit::{prelude::*, *};
use sync::wants;
use ui::{ActiveLook, color, time};

use super::{ThreadPage, model::short};
use crate::{
    avatar,
    bits::{author, code_title, hstack, page_row},
    cards::{self, Subject},
    hub, open_link,
};

impl ThreadPage {
    pub(super) fn commits(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let account = self.subject.account;
        let key = wants::commits(&self.subject.repo, self.subject.number).key();
        let commits: Option<Vec<CommitItem>> = hub(cx).read(cx).store.list(account, &key).ok().flatten();
        let Some(commits) = commits else { return self.nothing_yet(cx) };
        let count = commits.len();
        let rows = commits.into_iter().enumerate().map(|(i, commit)| {
            let who = commit.author.as_ref().map(|u| u.login.clone());
            let who = who.or(commit.commit.author.as_ref().map(|a| a.name.clone())).unwrap_or_default();
            let picture = commit.author.as_ref().map(|u| u.avatar_url.clone()).unwrap_or_default();
            let when = commit.commit.committer.as_ref().map(|c| time::ago(&c.date, time::now())).unwrap_or_default();
            let url = commit.html_url.clone();
            let sha = commit.sha.clone();
            hstack(12.)
                .id(("commit", i))
                .w_full()
                .px(px(16.))
                .py(px(10.))
                .when(i + 1 < count, |d| d.border_b_1().border_color(color(p.border_muted)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(cards::pointed(
                            div()
                                .id("title")
                                .role(Role::Link)
                                .truncate()
                                .cursor_pointer()
                                .text_size(px(16.))
                                .line_height(px(24.))
                                .font_weight(FontWeight::MEDIUM)
                                .hover(|s| s.text_color(color(p.fg_link)))
                                .on_click(move |e, _, cx| open_link(account, &url, e.modifiers().secondary(cx), cx))
                                .child(code_title(commit.title(), cx)),
                            account,
                            Subject::Commit { repo: self.subject.repo.clone(), rev: commit.sha.clone() },
                        ))
                        .child(
                            hstack(6.)
                                .text_size(px(12.))
                                .text_color(color(p.fg_muted))
                                .child(avatar(account, &picture, 16., cx))
                                .child(author(account, commit.author.as_ref(), &who))
                                .child(format!("committed {when}")),
                        ),
                )
                .child(
                    div()
                        .id("sha")
                        .role(Role::Button)
                        .aria_label("Copy the commit's id")
                        .flex_none()
                        .h(px(28.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .font_family(cx.look().code_font.clone())
                        .text_size(px(12.))
                        .text_color(color(p.fg_muted))
                        .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                        .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(sha.clone())))
                        .tooltip(|window, cx| ui::Tooltip::new("Copy id").build(window, cx))
                        .child(short(&commit.sha).to_string()),
                )
        });
        let list = div().rounded(px(6.)).border_1().border_color(color(p.border_default)).children(rows);
        div()
            .id("commits")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .pt(self.room() + px(24.))
            .pb(px(24.))
            .child(page_row(window, list))
            .into_any_element()
    }
}
