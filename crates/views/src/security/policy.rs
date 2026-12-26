//! The security policy, `SECURITY.md`.

use github::{code::GitTree, models::Repository};
use gpui_kit::{prelude::*, *};
use render::links::FilePlace;
use sync::{Want, code};
use ui::{ActiveLook, Button, color};

use crate::{
    Route,
    document::Document,
    hub,
    insights::{Part, Tries, boxed, missing, start},
};

const POLICY_PATHS: [&str; 3] = ["SECURITY.md", ".github/SECURITY.md", "docs/SECURITY.md"];

#[derive(Debug, Clone, PartialEq, Eq)]
enum PolicyState {
    Pending,
    Found(String),
    Missing,
    Truncated,
}

fn find_policy(tree: &GitTree) -> PolicyState {
    let files = || tree.tree.iter().filter(|e| e.kind.is_empty() || e.kind == "blob").map(|e| e.path.as_str());
    if let Some(path) = POLICY_PATHS.iter().find_map(|wanted| files().find(|path| path.eq_ignore_ascii_case(wanted))) {
        PolicyState::Found(path.to_string())
    } else if tree.truncated {
        PolicyState::Truncated
    } else {
        PolicyState::Missing
    }
}

/// Whether there is a policy, if the list of files can say.
pub(super) fn is_there(tree: &GitTree) -> Option<bool> {
    match find_policy(tree) {
        PolicyState::Found(_) => Some(true),
        PolicyState::Missing => Some(false),
        PolicyState::Pending | PolicyState::Truncated => None,
    }
}

pub struct Policy {
    account: u64,
    repo: String,
    state: PolicyState,
    html_loaded: bool,
    document: Entity<Document>,
    can_push: bool,
    default_branch: String,
    tries: Tries,
}

impl Policy {
    pub fn new(account: u64, repo: String, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            account,
            repo,
            state: PolicyState::Pending,
            html_loaded: false,
            document: cx.new(|_| Document::new(account)),
            can_push: false,
            default_branch: String::new(),
            tries: Tries::new(),
        };
        start(&mut this, cx);
        this
    }
}

impl Part for Policy {
    fn account(&self) -> u64 {
        self.account
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        let mut list = vec![code::tree(&self.repo, "", true), code::repository(&self.repo)];
        if let PolicyState::Found(path) = &self.state {
            list.push(code::blob_html(&self.repo, "", path));
        }
        list
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let (state, body, repo_meta) = {
            let hub = hub(cx).read(cx);
            let state = hub
                .saved::<GitTree>(self.account, &code::tree(&self.repo, "", true))
                .map_or(PolicyState::Pending, |tree| find_policy(&tree));
            let body = match &state {
                PolicyState::Found(path) => {
                    let place = FilePlace::new(&self.repo, "", path);
                    let want = code::blob_html(&self.repo, "", path);
                    hub.store.page(self.account, &want.key()).ok().flatten().map(|saved| (saved.body, place))
                }
                _ => None,
            };
            let repo_meta = hub
                .saved::<Repository>(self.account, &code::repository(&self.repo))
                .map(|meta| (meta.permissions.push, meta.default_branch.clone()));
            (state, body, repo_meta)
        };
        self.state = state;
        if let Some((can_push, default_branch)) = repo_meta {
            self.can_push = can_push;
            self.default_branch = default_branch;
        }
        if let Some((html, place)) = body {
            self.html_loaded = true;
            self.document.update(cx, |doc, cx| doc.set_html(&html, place, cx));
        } else {
            self.html_loaded = false;
        }
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Policy {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.state {
            PolicyState::Pending => {
                missing(self, &code::tree(&self.repo, "", true), "This repository has no security policy yet.", cx)
            }
            PolicyState::Found(path) if !self.html_loaded => {
                missing(self, &code::blob_html(&self.repo, "", path), "This security policy is empty.", cx)
            }
            PolicyState::Found(_) => {
                // Document scrolls by itself and needs a sized parent.
                boxed(cx)
                    .size_full()
                    .child(div().flex_1().min_h_0().size_full().child(self.document.clone()))
                    .into_any_element()
            }
            PolicyState::Truncated => boxed(cx)
                .p(px(24.))
                .text_size(px(14.))
                .text_color(color(cx.palette().fg_muted))
                .child("GitHub's list of files is too long to look for a policy.")
                .into_any_element(),
            PolicyState::Missing => {
                let p = cx.palette();
                let add = self.can_push.then(|| {
                    let (account, repo, rev) = (self.account, self.repo.clone(), self.default_branch.clone());
                    Button::new("add-security-policy").small().label("Add a policy").on_click(move |e, _, cx| {
                        let route = Route::NewFile { repo: repo.clone(), rev: rev.clone(), folder: String::new() };
                        let background = e.modifiers().secondary(cx);
                        hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, background, cx));
                    })
                });
                boxed(cx)
                    .p(px(24.))
                    .gap(px(12.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .text_color(color(p.fg_muted))
                            .child("This repository has no security policy yet."),
                    )
                    .children(add.map(|button| div().flex().child(button)))
                    .into_any_element()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use github::code::TreeEntry;

    use super::*;

    fn blob(path: &str) -> TreeEntry {
        TreeEntry { path: path.into(), kind: "blob".into(), ..Default::default() }
    }

    #[test]
    fn finds_policy_in_standard_places_any_case() {
        let tree = GitTree { tree: vec![blob("README.md"), blob("docs/security.md")], ..Default::default() };
        assert_eq!(find_policy(&tree), PolicyState::Found("docs/security.md".into()));

        let both = GitTree {
            tree: vec![blob("docs/SECURITY.md"), blob(".github/Security.MD"), blob("security.md")],
            ..Default::default()
        };
        assert_eq!(find_policy(&both), PolicyState::Found("security.md".into()));
    }

    #[test]
    fn handles_missing_and_truncated_trees() {
        let empty = GitTree { tree: vec![blob("README.md")], truncated: false, ..Default::default() };
        assert_eq!(find_policy(&empty), PolicyState::Missing);

        let cut = GitTree { tree: vec![blob("README.md")], truncated: true, ..Default::default() };
        assert_eq!(find_policy(&cut), PolicyState::Truncated);

        let cut_with_policy =
            GitTree { tree: vec![blob(".github/SECURITY.md")], truncated: true, ..Default::default() };
        assert_eq!(find_policy(&cut_with_policy), PolicyState::Found(".github/SECURITY.md".into()));
    }
}
