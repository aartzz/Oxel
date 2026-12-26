//! Gist header commands. A star command remembers which way it goes.
use super::*;
use crate::page::{Question, action};

#[derive(Clone, PartialEq)]
pub(super) enum What {
    Star(bool),
    Show(Tab),
    Revision(String),
    Comment(String),
    Fork,
    Edit,
    Link,
    Embed,
    Git,
    Clone,
    Web,
    Delete,
}
#[derive(Clone, PartialEq)]
pub(super) struct Offer {
    pub id: &'static str,
    pub name: &'static str,
    pub icon: Octicon,
    pub what: What,
    pub menu: bool,
}
impl GistPage {
    pub(super) fn offers(&self, cx: &App) -> Vec<Offer> {
        use What::*;
        let mut all = vec![];
        if hub(cx).read(cx).account(self.account).is_none() {
            return all;
        }
        let mut add = |id, name, icon, what, menu| all.push(Offer { id, name, icon, what, menu });
        if let Some(stars) = &self.stars {
            if stars.viewer_has_starred {
                add("star-gist", "Unstar", Octicon::StarFill, Star(false), false);
            } else {
                add("star-gist", "Star", Octicon::Star, Star(true), false);
            }
        }
        for (id, name, icon, tab) in TABS {
            if self.tab != tab {
                add(id, name, icon, Show(tab), false);
            }
        }
        if self.tab == Tab::Revisions
            && let Some(sha) = &self.revision
        {
            add("open-revision", "Show the files of this revision", Octicon::Code, Revision(sha.clone()), false);
        }
        if self.tab == Tab::Files
            && let Some(body) = self.comment_body(cx)
        {
            add("send-comment", "Comment", Octicon::Comment, Comment(body), false);
        }
        let mine = self.is_mine(cx);
        if !mine && self.gist.is_some() && self.forking.is_none() {
            add("fork-gist", "Fork", Octicon::RepoForked, Fork, false);
        }
        if mine && self.sha.is_none() {
            add("edit-gist", "Edit", Octicon::Pencil, Edit, false);
        }
        add("gist-link", "Copy link", Octicon::Link, Link, true);
        add("gist-embed", "Copy embed code", Octicon::Code, Embed, true);
        add("gist-git", "Copy clone address", Octicon::Copy, Git, true);
        add("clone-gist", "Clone…", Octicon::Download, Clone, true);
        add("gist-web", "Open in browser", Octicon::LinkExternal, Web, true);
        if mine {
            add("delete-gist", "Delete gist…", Octicon::Trash, Delete, true);
        }
        all
    }
    pub(super) fn page_actions(&self, cx: &mut Context<Self>) -> Vec<crate::PageAction> {
        self.offers(cx)
            .into_iter()
            .map(|o| action(o.id, o.name, o.icon, cx, move |this, w, cx| this.take(&o, w, cx)))
            .collect()
    }
    fn current(&self, o: &Offer, w: &mut Window, cx: &mut App) -> bool {
        if self.offers(cx).contains(o) {
            return true;
        }
        w.push_notification(ui::Notification::warning("This gist has changed. Choose the command again."), cx);
        false
    }
    pub(super) fn take(&mut self, o: &Offer, w: &mut Window, cx: &mut Context<Self>) {
        use What::*;
        if !self.current(o, w, cx) {
            return;
        }
        let id = self.id.clone();
        let owner = self.owner.clone();
        let url = || self.route().unwrap().url();
        let git = || format!("https://gist.github.com/{id}.git");
        match o.what.clone() {
            Show(tab) => self.show_tab(tab, cx),
            Revision(sha) => self.open(Route::Gist { owner, id, sha: Some(sha) }, cx),
            Comment(_) => self.comment(w, cx),
            Star(on) => {
                self.act(GistChange::Star { owner, id, on }, cx);
            }
            Fork => {
                self.fork_refused = None;
                self.forking = self.act(GistChange::Fork { id }, cx);
                cx.notify();
            }
            Edit => self.open(Route::EditGist { owner, id }, cx),
            Link => cx.write_to_clipboard(ClipboardItem::new_string(url())),
            Embed => cx.write_to_clipboard(ClipboardItem::new_string(format!(
                "<script src=\"https://gist.github.com/{owner}/{id}.js\"></script>"
            ))),
            Git => cx.write_to_clipboard(ClipboardItem::new_string(git())),
            Clone => hub(cx).clone().update(cx, |h, cx| {
                h.clone_prefill = Some(git());
                h.open(0, Route::Clones, false, cx);
            }),
            Web => crate::leave(&url(), crate::Gap::SamePage, cx),
            Delete => {
                let view = cx.weak_entity();
                let o = o.clone();
                Question {
                    title: "Delete this gist?".into(),
                    about: "Its files, revisions and comments are gone for good. Forks of it stay.".into(),
                    danger: true,
                }
                .ask("Delete gist", w, cx, move |w, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if this.current(&o, w, cx) && this.act(GistChange::Delete { id: id.clone() }, cx).is_some() {
                            this.open(Route::Gists { login: String::new(), tab: Default::default() }, cx);
                        }
                    });
                });
            }
        }
    }
}

#[cfg(test)]
mod offer_checks {
    use super::*;
    use crate::{
        Page,
        code::testing::{self, Opened},
    };
    use core::prelude::v1::test;

    #[gpui_kit::test]
    fn a_star_cannot_turn_into_an_unstar(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        testing::install(dir.path(), cx);
        let store = cx.update(|cx| crate::hub(cx).read(cx).store.clone());

        let page = Opened::new(cx, |w, cx| GistPage::new(1, "other".into(), "abc".into(), None, w, cx));
        let star = page.update(cx, |p, _, cx| {
            p.gist = Some(Gist::default());
            assert!(!p.actions(cx).iter().any(|a| matches!(a.id, "edit-gist" | "delete-gist" | "star-gist")));
            p.stars = Some(GistStars::default());
            p.actions(cx).into_iter().find(|a| a.id == "star-gist").unwrap()
        });
        page.update(cx, |p, _, _| p.stars.as_mut().unwrap().viewer_has_starred = true);
        page.run(cx, &star);
        assert_eq!(store.outbox(Some(1)).unwrap().len(), 0);
        page.update(cx, |p, _, cx| {
            p.gist = Some(Gist::default());
            p.stars = Some(GistStars::default());
            p.owner = "ana".into();
            assert!(p.actions(cx).iter().any(|a| a.id == "delete-gist"));
            assert!(!p.actions(cx).iter().any(|a| a.id == "fork-gist"));
            p.owner = "other".into();
        });
        page.run(cx, &star);
        assert_eq!(store.outbox(Some(1)).unwrap().len(), 1);
    }
}
