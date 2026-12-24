//! General settings: name, default branch, features, pull requests, pushes and the danger zone.

use github::{access::ImmutableReleases, editing::Branch, models::Repository};
use gpui_kit::{prelude::*, *};
use serde_json::json;
use sync::{
    Want, code, editing,
    repo_settings::{Field, SettingChange, immutable_releases},
};
use ui::{ActiveLook, Button, Disableable, Input, InputEvent, InputState, WindowExt, color};

use super::{
    danger::{self, Ask},
    form::{self, Form, choice, row, switch},
    meta,
};
use crate::{
    bits::{hstack, strong, vstack},
    hub,
    insights::{Part, Tries, boxed, card, missing, scrolled, start},
    repos::small_note,
};

pub(super) struct General {
    account: u64,
    repo: String,
    form: Entity<Form>,
    name: Entity<InputState>,
    tries: Tries,
}

/// Title and message of a commit, which GitHub only takes together.
type Texts = (&'static str, &'static str, &'static str);

const MERGE_TEXTS: [Texts; 3] = [
    ("Default message", "MERGE_MESSAGE", "PR_TITLE"),
    ("Title of the pull request", "PR_TITLE", "BLANK"),
    ("Title and description", "PR_TITLE", "PR_BODY"),
];

const SQUASH_TEXTS: [Texts; 4] = [
    ("Default message", "COMMIT_OR_PR_TITLE", "COMMIT_MESSAGES"),
    ("Title of the pull request", "PR_TITLE", "BLANK"),
    ("Title and commit details", "PR_TITLE", "COMMIT_MESSAGES"),
    ("Title and description", "PR_TITLE", "PR_BODY"),
];

fn texts(
    all: &[Texts],
    (title, message): (Field, Field),
    now: (Option<&str>, Option<&str>),
) -> (Option<usize>, Vec<(SharedString, SettingChange)>) {
    let at = all.iter().position(|(_, t, m)| (Some(*t), Some(*m)) == now);
    let options = all.iter().map(|(name, t, m)| {
        let both = [(title, json!(t)), (message, json!(m))];
        ((*name).into(), SettingChange::Fields(both.into()))
    });
    (at, options.collect())
}

impl General {
    pub fn new(account: u64, repo: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let form = cx.new(|cx| Form::new(account, repo.clone(), cx));
        cx.observe(&form, |_, _, cx| cx.notify()).detach();
        let now = repo.split('/').next_back().unwrap_or_default().to_string();
        let name = cx.new(|cx| InputState::new(window, cx).default_value(now));
        cx.subscribe(&name, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let mut this = Self { account, repo, form, name, tries: Tries::default() };
        start(&mut this, cx);
        this
    }

    fn flag(&self, name: &'static str, about: &'static str, field: Field, on: Option<bool>, cx: &App) -> Div {
        switch(&self.form, name, about, on, move |on| SettingChange::field(field, on), cx)
    }

    fn basics(&self, meta: &Repository, cx: &App) -> Div {
        let (account, repo) = (self.account, self.repo.clone());
        let to = danger::new_name(&self.name.read(cx).value(), &meta.name);
        let becomes = to.as_ref().filter(|to| **to != self.name.read(cx).value().trim());
        let becomes = becomes.map(|to| small_note(format!("It will be called {to}."), cx));
        let rename = Button::new("rename").label("Rename…").disabled(to.is_none()).on_click(move |_, window, cx| {
            if let Some(to) = to.clone() {
                danger::open(account, &repo, Ask::Rename { to }, window, cx);
            }
        });
        let name = vstack(6.)
            .child(strong("Repository name"))
            .child(
                hstack(8.)
                    .child(div().flex_1().max_w(px(360.)).child(Input::new(&self.name).aria_label("Repository name")))
                    .child(rename),
            )
            .children(becomes);

        let branches = hub(cx).read(cx).saved::<Vec<Branch>>(self.account, &editing::branches(&self.repo));
        let mut names: Vec<String> = branches.iter().flat_map(|all| all.iter().map(|b| b.name.clone())).collect();
        if !names.contains(&meta.default_branch) {
            names.insert(0, meta.default_branch.clone());
        }
        let like = SettingChange::field(Field::DefaultBranch, meta.default_branch.clone());
        let (from, repo, form) = (meta.default_branch.clone(), self.repo.clone(), self.form.clone());
        let about = "New pull requests go to this branch, and it's what people see first.";
        let branch = row(
            &self.form,
            "Default branch",
            about,
            &like,
            |locked| {
                let asked = Ask::Branch { from: from.clone() };
                let rename = Button::new("rename-branch").label("Rename…").on_click(move |_, window, cx| {
                    danger::open(account, &repo, asked.clone(), window, cx);
                });
                hstack(8.)
                    .flex_none()
                    .child(branches_button(names, from, locked, form))
                    .child(rename)
                    .into_any_element()
            },
            cx,
        );
        let template = "People can make new repositories with the same folders and files.";
        card("General", "Each change is saved at once.", cx).child(name).child(branch).child(self.flag(
            "Template repository",
            template,
            Field::IsTemplate,
            meta.is_template,
            cx,
        ))
    }

    fn features(&self, meta: &Repository, cx: &App) -> Div {
        let id = meta.node_id.clone();
        let talks = switch(
            &self.form,
            "Discussions",
            "A place for questions and talk that isn't about one task.",
            meta.has_discussions,
            move |on| SettingChange::Discussions { id: id.clone(), on },
            cx,
        );
        let who = [("Everybody", "all"), ("Collaborators only", "collaborators_only")];
        let now = who.iter().position(|(_, v)| meta.pull_request_creation_policy.as_deref() == Some(v));
        let who = who.map(|(name, v)| (name.into(), SettingChange::field(Field::PullRequestCreationPolicy, v)));
        let creation = meta.pull_request_creation_policy.is_some().then(|| {
            choice(&self.form, "Who can open pull requests", "Collaborators always can.", now, who.into(), cx)
        });
        // GitHub only takes it there.
        let forks = (meta.owner.kind == "Organization" && meta.private).then(|| {
            let about = "People who can read this private repository may fork it.";
            self.flag("Allow forking", about, Field::AllowForking, meta.allow_forking, cx)
        });
        card("Features", "What is switched off keeps its content, and comes back with it.", cx)
            .child(self.flag("Issues", "Tasks, ideas and bugs.", Field::HasIssues, meta.has_issues, cx))
            .child(talks)
            .child(self.flag(
                "Projects",
                "Boards, tables and roadmaps of issues.",
                Field::HasProjects,
                meta.has_projects,
                cx,
            ))
            .child(self.flag("Wiki", "Pages of documentation beside the code.", Field::HasWiki, meta.has_wiki, cx))
            .child(self.flag(
                "Pull requests",
                "Changes that people propose.",
                Field::HasPullRequests,
                meta.has_pull_requests,
                cx,
            ))
            .children(creation)
            .children(forks)
    }

    fn merging(&self, meta: &Repository, cx: &App) -> Div {
        let message = |name, all: &[Texts], fields, now: (&Option<String>, &Option<String>)| {
            let (now, options) = texts(all, fields, (now.0.as_deref(), now.1.as_deref()));
            choice(&self.form, name, "What the commit says, unless someone changes it.", now, options, cx).pl(px(24.))
        };
        let merge = (meta.allow_merge_commit == Some(true)).then(|| {
            let fields = (Field::MergeCommitTitle, Field::MergeCommitMessage);
            message(
                "Message of merge commits",
                &MERGE_TEXTS,
                fields,
                (&meta.merge_commit_title, &meta.merge_commit_message),
            )
        });
        let squash = (meta.allow_squash_merge == Some(true)).then(|| {
            let fields = (Field::SquashMergeCommitTitle, Field::SquashMergeCommitMessage);
            let now = (&meta.squash_merge_commit_title, &meta.squash_merge_commit_message);
            message("Message of squashed commits", &SQUASH_TEXTS, fields, now)
        });
        card("Merging pull requests", "At least one of the three ways has to stay on.", cx)
            .child(self.flag(
                "Merge commits",
                "All commits, with one that joins them.",
                Field::AllowMergeCommit,
                meta.allow_merge_commit,
                cx,
            ))
            .children(merge)
            .child(self.flag(
                "Squash merging",
                "One commit for the whole pull request.",
                Field::AllowSquashMerge,
                meta.allow_squash_merge,
                cx,
            ))
            .children(squash)
            .child(self.flag(
                "Rebase merging",
                "Each commit by itself, without a merge commit.",
                Field::AllowRebaseMerge,
                meta.allow_rebase_merge,
                cx,
            ))
            .child(self.flag(
                "Suggest updating branches",
                "Offers it whenever the base has new commits.",
                Field::AllowUpdateBranch,
                meta.allow_update_branch,
                cx,
            ))
            .child(self.flag(
                "Auto-merge",
                "A pull request can merge by itself once everything it needs is there.",
                Field::AllowAutoMerge,
                meta.allow_auto_merge,
                cx,
            ))
            .child(self.flag(
                "Delete merged branches",
                "The branch of a pull request goes away after merging. It can be restored.",
                Field::DeleteBranchOnMerge,
                meta.delete_branch_on_merge,
                cx,
            ))
    }

    fn commits(&self, meta: &Repository, cx: &App) -> Div {
        let want = immutable_releases(&self.repo);
        let hub = hub(cx).read(cx);
        let saved = hub.saved::<ImmutableReleases>(self.account, &want);
        let page = hub.engine.page_state(self.account, &want.key());
        // "Not found" is GitHub's word for off.
        let off = page.error.as_deref().is_some_and(|e| e.to_ascii_lowercase().starts_with("not found"));
        let on = if off { Some(false) } else { saved.as_ref().map(|s| s.enabled) };
        let fixed = "Files and tag of a release can't be changed after it's published.";
        let releases = if saved.is_some_and(|s| s.enforced_by_owner) {
            let like = SettingChange::ImmutableReleases { on: true };
            let words = format!("{fixed} The organization switched this on for all its repositories.");
            row(&self.form, "Immutable releases", words, &like, |_| small_note("On", cx).into_any_element(), cx)
        } else {
            switch(&self.form, "Immutable releases", fixed, on, |on| SettingChange::ImmutableReleases { on }, cx)
        };
        let signoff = "Whoever commits on github.com has to agree to the terms of the project.";
        card("Commits and releases", "", cx)
            .child(self.flag(
                "Sign off commits on the web",
                signoff,
                Field::WebCommitSignoffRequired,
                meta.web_commit_signoff_required.or(Some(false)),
                cx,
            ))
            .child(releases)
    }
}

/// Another default branch affects everybody, so it asks first.
fn branches_button(names: Vec<String>, now: String, locked: bool, form: Entity<Form>) -> impl IntoElement {
    use ui::{DropdownMenu, PopupMenuItem};
    Button::new("default-branch")
        .accessibility_label(format!("Default branch: {now}"))
        .child(div().max_w(px(200.)).truncate().child(now.clone()))
        .dropdown_caret(true)
        .disabled(locked)
        .dropdown_menu(move |mut menu, _, _| {
            menu = menu.max_h(px(320.)).scrollable(true);
            for name in &names {
                let (to, form, is_now) = (name.clone(), form.clone(), *name == now);
                let item = PopupMenuItem::new(name.clone()).checked(is_now);
                menu = menu.item(item.on_click(move |_, window, cx| {
                    if !is_now {
                        ask_branch(to.clone(), form.clone(), window, cx);
                    }
                }));
            }
            menu
        })
}

fn ask_branch(to: String, form: Entity<Form>, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, _| {
        let (form, name) = (form.clone(), to.clone());
        let yes = Button::new("branch-yes").label("Change it").on_click(move |_, window, cx| {
            form.update(cx, |form, cx| form.send(SettingChange::field(Field::DefaultBranch, name.clone()), cx));
            window.close_dialog(cx);
        });
        let no = Button::new("branch-no").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx));
        let words = format!("New pull requests and clones will use {to}. Open pull requests keep their base.");
        let inner = vstack(16.).py(px(8.)).child(words).child(hstack(8.).justify_end().child(no).child(yes));
        dialog.title("Change the default branch?").w(px(480.)).child(inner)
    });
}

impl Part for General {
    fn account(&self) -> u64 {
        self.account
    }

    fn fresh(&self) -> u64 {
        super::FRESH
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        vec![code::repository(&self.repo), editing::branches(&self.repo), immutable_releases(&self.repo)]
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for General {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(meta) = meta(self.account, &self.repo, cx) else {
            return missing(self, &code::repository(&self.repo), "Nothing is known about this repository.", cx);
        };
        let zone = danger::zone(self.account, &self.repo, meta.visibility == "public", meta.archived, cx);
        let all = vstack(24.);
        let all = if meta.archived {
            let words = "This repository is archived, so its settings can only be read. Unarchive it to change them.";
            let p = cx.palette();
            all.child(boxed(cx).p(px(16.)).bg(color(p.bg_attention_muted)).child(words))
        } else {
            all.child(self.basics(&meta, cx))
                .child(self.features(&meta, cx))
                .child(self.merging(&meta, cx))
                .child(self.commits(&meta, cx))
        };
        // Refused changes of a row that isn't shown now, such as the message of a way that is off.
        let hidden = self.form.read(cx).refused().filter(|_| meta.archived);
        let hidden: Vec<_> = hidden.map(|old| form::refusal(&self.form, old, cx)).collect();
        scrolled("general-settings", all.children(hidden).child(zone))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn title_and_message_go_together() {
        let fields = (Field::SquashMergeCommitTitle, Field::SquashMergeCommitMessage);
        let (now, options) = texts(&SQUASH_TEXTS, fields, (Some("PR_TITLE"), Some("PR_BODY")));
        assert_eq!(now, Some(3));
        let SettingChange::Fields(sent) = &options[1].1 else { panic!() };
        assert_eq!((&sent[&fields.0], &sent[&fields.1]), (&json!("PR_TITLE"), &json!("BLANK")));
        assert_eq!(texts(&MERGE_TEXTS, fields, (None, None)).0, None);
    }
}
