//! The profile README box on the Overview tab: `LOGIN/LOGIN` for people,
//! `ORG/.github/profile/README.md` for organizations.

use std::rc::Rc;

use github::profile::Profile;
use gpui_kit::{prelude::*, *};
use render::links::FilePlace;
use sync::{Want, code, profile as wants};
use ui::{ActiveLook, Button, ButtonVariants, Octicon, color};

use super::ProfilePage;
use crate::{
    Route,
    bits::hstack,
    content::{Draw, OnFold},
    hub,
};

/// The want and relative-link anchor for a person's or organization's profile README.
pub(super) fn readme_want(login: &str, is_org: bool) -> (Want, FilePlace) {
    if is_org {
        (wants::org_readme(login), FilePlace::new(&format!("{login}/.github"), "", "profile/README.md"))
    } else {
        let repo = format!("{login}/{login}");
        (code::readme(&repo, ""), FilePlace::new(&repo, "", "README.md"))
    }
}

impl ProfilePage {
    pub(super) fn reload_readme(&mut self, cx: &App) {
        let (want, place) = readme_want(&self.login, self.is_org());
        let saved = hub(cx).read(cx).store.page(self.account, &want.key()).ok().flatten();
        // A 404 is cached as an empty string via `empty_on_404`; treat that as no README.
        self.readme = saved
            .filter(|page| !page.body.trim().is_empty())
            .map(|page| render::html::parse_at(&page.body, Some(&place)))
            .unwrap_or_default();
    }

    pub(super) fn readme_head(&self, profile: &Profile, cx: &App) -> AnyElement {
        let p = cx.palette();
        let from = if profile.is_org() {
            format!("{}/.github / profile/README.md", self.login)
        } else {
            format!("{} / README.md", self.login)
        };
        let edit = profile.is_viewer.then(|| {
            let account = self.account;
            let repo = format!("{}/{}", self.login, self.login);
            Button::new("edit-readme")
                .xsmall()
                .ghost()
                .icon(Octicon::Pencil)
                .accessibility_label("Edit")
                .tooltip("Edit")
                .on_click(move |e, _, cx| {
                    let route = Route::EditFile { repo: repo.clone(), rev: String::new(), path: "README.md".into() };
                    hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, e.modifiers().secondary(cx), cx));
                })
        });
        hstack(6.)
            .px(px(24.))
            .pt(px(14.))
            .pb(px(12.))
            .rounded_t(px(6.))
            .border_1()
            .border_b_0()
            .border_color(color(p.border_default))
            .text_size(px(12.))
            .font_family(cx.look().code_font.clone())
            .child(div().flex_1().min_w_0().truncate().child(from))
            .children(edit)
            .into_any_element()
    }

    pub(super) fn readme_block(
        &self,
        block_index: usize,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = cx.palette();
        let Some(block) = self.readme.get(block_index) else {
            return div().into_any_element();
        };
        let last = block_index + 1 == self.readme.len();
        let view = cx.weak_entity();
        let on_fold: OnFold = Rc::new(move |fold, _, cx| {
            let _ = view.update(cx, |this, cx| {
                if !this.folds.remove(&fold) {
                    this.folds.insert(fold);
                }
                this.list.remeasure();
                cx.notify();
            });
        });
        let mut draw = Draw::new(self.account, 2, &self.folds, on_fold, width - 50.)
            .document()
            .at(block_index, block_index as u64);
        div()
            .when(last, |d| d.pb(px(24.)))
            .child(
                div()
                    // Without this a heading's margin leaks out, and with it the border ends.
                    .flex()
                    .flex_col()
                    .px(px(24.))
                    .pb(px(16.))
                    .border_l_1()
                    .border_r_1()
                    .border_color(color(p.border_default))
                    .when(last, |d| d.border_b_1().rounded_b(px(6.)).pb(px(24.)))
                    .child(draw.block(block, Some(window), cx)),
            )
            .into_any_element()
    }
}
