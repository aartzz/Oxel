//! Community standards checklist for a repository.

use github::{
    code::GitTree,
    insights::{Community, CommunityFile},
    models::Repository,
};
use gpui_kit::{prelude::*, *};
use sync::{Want, code, insights as wants};
use ui::{ActiveLook, Button, Octicon, color, octicon};

use super::{Part, Tries, boxed, missing, scrolled, start};
use crate::{
    Route,
    bits::{hstack, strong, vstack},
    hub, open_link,
};

const SECURITY_PATHS: [&str; 3] = ["SECURITY.md", ".github/SECURITY.md", "docs/SECURITY.md"];

#[derive(Debug, Clone, PartialEq, Eq)]
struct CheckItem {
    name: &'static str,
    present: bool,
    added_label: String,
    url: Option<String>,
    /// Target folder for `Route::NewFile` when the item is missing.
    add_folder: Option<&'static str>,
}

/// What the repository's files say that GitHub's answer doesn't.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Found {
    policy: Option<String>,
    /// GitHub's answer only knows the old single file, not a folder of templates.
    issue_templates: bool,
    /// GitHub cut the list of files, so what wasn't found can still be there.
    cut: bool,
}

fn look_through(tree: &GitTree) -> Found {
    let files = || tree.tree.iter().filter(|e| e.kind.is_empty() || e.kind == "blob").map(|e| e.path.as_str());
    let policy = SECURITY_PATHS.iter().find_map(|wanted| files().find(|path| path.eq_ignore_ascii_case(wanted)));
    let template = |path: &str| {
        let path = path.to_ascii_lowercase();
        path.strip_prefix(".github/issue_template/").is_some_and(|name| {
            let ending = name.rsplit('.').next().unwrap_or("");
            matches!(ending, "md" | "yml" | "yaml") && !matches!(name, "config.yml" | "config.yaml")
        })
    };
    let mut in_github = files().filter(|path| path.as_bytes().first() == Some(&b'.'));
    Found { policy: policy.map(Into::into), issue_templates: in_github.any(template), cut: tree.truncated }
}

fn file_item(
    name: &'static str,
    file: Option<&CommunityFile>,
    add_folder: &'static str,
    use_file_name: bool,
) -> CheckItem {
    let present = file.is_some();
    let added_label = if use_file_name {
        file.and_then(|f| f.name.as_deref()).filter(|s| !s.is_empty()).unwrap_or("Added").to_string()
    } else {
        "Added".into()
    };
    CheckItem {
        name,
        present,
        added_label,
        url: file.and_then(|f| f.html_url.clone()).filter(|u| !u.is_empty()),
        add_folder: Some(add_folder),
    }
}

fn checklist(profile: &Community, found: Option<&Found>, repo: &str, branch: &str) -> Vec<CheckItem> {
    let f = &profile.files;
    let mut items = vec![
        CheckItem {
            name: "Description",
            present: profile.description.as_deref().is_some_and(|d| !d.trim().is_empty()),
            added_label: "Added".into(),
            url: None,
            add_folder: None,
        },
        file_item("README", f.readme.as_ref(), "", false),
        file_item("Code of conduct", f.code_of_conduct.as_ref().or(f.code_of_conduct_file.as_ref()), "", false),
        file_item("Contributing", f.contributing.as_ref(), "", false),
        file_item("License", f.license.as_ref(), "", true),
        file_item("Issue templates", f.issue_template.as_ref(), ".github/ISSUE_TEMPLATE", false),
        file_item("Pull request template", f.pull_request_template.as_ref(), ".github", false),
    ];
    if let Some(item) = items.iter_mut().find(|i| i.name == "Issue templates")
        && found.is_some_and(|f| f.issue_templates)
    {
        item.present = true;
    }
    if let Some(found) = found.filter(|f| f.policy.is_some() || !f.cut) {
        let found = found.policy.as_deref();
        let rev = if branch.is_empty() { "HEAD" } else { branch };
        items.push(CheckItem {
            name: "Security policy",
            present: found.is_some(),
            added_label: "Added".into(),
            url: found.map(|path| format!("https://github.com/{repo}/blob/{rev}/{path}")),
            add_folder: Some(".github"),
        });
    }
    items
}

pub struct CommunityPart {
    account: u64,
    repo: String,
    profile: Option<Community>,
    found: Option<Found>,
    can_push: bool,
    default_branch: String,
    tries: Tries,
}

impl CommunityPart {
    pub fn new(account: u64, repo: String, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            account,
            repo,
            profile: None,
            found: None,
            can_push: false,
            default_branch: String::new(),
            tries: Tries::new(),
        };
        start(&mut this, cx);
        this
    }
}

impl Part for CommunityPart {
    fn account(&self) -> u64 {
        self.account
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        vec![wants::community(&self.repo), code::repository(&self.repo), code::tree(&self.repo, "", true)]
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let hub = hub(cx).read(cx);
        self.profile = hub.saved::<Community>(self.account, &wants::community(&self.repo)).map(|c| (*c).clone());
        self.found = hub.saved::<GitTree>(self.account, &code::tree(&self.repo, "", true)).map(|t| look_through(&t));
        if let Some(meta) = hub.saved::<Repository>(self.account, &code::repository(&self.repo)) {
            self.can_push = meta.permissions.push;
            self.default_branch = meta.default_branch.clone();
        }
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for CommunityPart {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let want = wants::community(&self.repo);
        let Some(profile) = &self.profile else {
            return scrolled("community", missing(self, &want, "No community profile yet.", cx));
        };
        let p = cx.palette();
        let pct = profile.health_percentage.min(100);
        let progress = div()
            .w_full()
            .h(px(8.))
            .rounded_full()
            .overflow_hidden()
            .bg(color(p.bg_neutral_muted))
            .when(pct > 0, |d| d.child(div().h_full().w(relative(pct as f32 / 100.)).bg(color(p.bg_success_emphasis))));
        let header = vstack(8.)
            .p(px(16.))
            .child(hstack(12.).flex_wrap().justify_between().child(strong(format!("{pct}% complete"))).child(
                div().text_size(px(12.)).text_color(color(p.fg_muted)).child("Recommended community health files"),
            ))
            .child(progress);

        let items = checklist(profile, self.found.as_ref(), &self.repo, &self.default_branch);
        let account = self.account;
        let repo = self.repo.clone();
        let branch = self.default_branch.clone();
        let can_push = self.can_push;
        let rows = items.into_iter().enumerate().map(|(i, item)| {
            let icon = if item.present {
                octicon(Octicon::CheckCircleFill, p.fg_success)
            } else {
                octicon(Octicon::DotFill, p.fg_attention)
            };
            let right: Option<AnyElement> = if item.present {
                match item.url {
                    Some(url) => {
                        let label = item.added_label.clone();
                        Some(
                            div()
                                .id(("community-file", i))
                                .role(Role::Link)
                                .aria_label(format!("Open {}", item.name))
                                .flex_none()
                                .text_size(px(12.))
                                .text_color(color(p.fg_link))
                                .cursor_pointer()
                                .hover(|s| s.underline())
                                .on_click(move |e, _, cx| {
                                    cx.stop_propagation();
                                    open_link(account, &url, e.modifiers().secondary(cx), cx);
                                })
                                .child(label)
                                .into_any_element(),
                        )
                    }
                    None => Some(
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(color(p.fg_muted))
                            .child(item.added_label)
                            .into_any_element(),
                    ),
                }
            } else if can_push && let Some(folder) = item.add_folder {
                let (repo, rev, folder) = (repo.clone(), branch.clone(), folder.to_string());
                Some(
                    Button::new(("community-add", i))
                        .small()
                        .label("Add")
                        .on_click(move |e, _, cx| {
                            let route = Route::NewFile { repo: repo.clone(), rev: rev.clone(), folder: folder.clone() };
                            let background = e.modifiers().secondary(cx);
                            hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, background, cx));
                        })
                        .into_any_element(),
                )
            } else {
                None
            };
            hstack(10.)
                .px(px(16.))
                .py(px(12.))
                .border_t_1()
                .border_color(color(p.border_muted))
                .child(icon.flex_none())
                .child(div().flex_1().min_w_0().truncate().child(item.name))
                .children(right)
        });
        scrolled("community", boxed(cx).child(header).children(rows))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use github::{code::TreeEntry, insights::CommunityFiles};

    use super::*;

    #[test]
    fn finds_security_policy_and_builds_checklist() {
        let tree = GitTree {
            tree: vec![
                TreeEntry { path: "README.md".into(), kind: "blob".into(), ..Default::default() },
                TreeEntry { path: ".github/SECURITY.md".into(), kind: "blob".into(), ..Default::default() },
            ],
            ..Default::default()
        };
        let found = look_through(&tree);
        assert_eq!(found.policy.as_deref(), Some(".github/SECURITY.md"));
        assert!(!found.issue_templates);

        let profile = Community {
            health_percentage: 71,
            description: Some("Fast client".into()),
            files: CommunityFiles {
                readme: Some(CommunityFile {
                    html_url: Some("https://github.com/acme/rocket/blob/main/README.md".into()),
                    ..Default::default()
                }),
                license: Some(CommunityFile {
                    name: Some("MIT License".into()),
                    html_url: Some("https://github.com/acme/rocket/blob/main/LICENSE".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            ..Default::default()
        };
        let without_tree = checklist(&profile, None, "acme/rocket", "main");
        assert_eq!(without_tree.len(), 7);
        assert!(without_tree[0].present);
        assert!(without_tree[1].present);
        assert!(!without_tree[2].present);
        assert_eq!(without_tree[4].added_label, "MIT License");

        let with_tree = checklist(&profile, Some(&found), "acme/rocket", "main");
        assert_eq!(with_tree.len(), 8);
        assert_eq!(with_tree[7].name, "Security policy");
        assert!(with_tree[7].present);
        assert_eq!(with_tree[7].url.as_deref(), Some("https://github.com/acme/rocket/blob/main/.github/SECURITY.md"));
    }
    #[test]
    fn a_cut_list_of_files_says_nothing_is_missing() {
        let file = |path: &str| TreeEntry { path: path.into(), kind: "blob".into(), ..Default::default() };
        let forms = [file(".github/ISSUE_TEMPLATE/config.yml"), file(".github/ISSUE_TEMPLATE/bug.yml")];
        let list = |tree: &GitTree| checklist(&Community::default(), Some(&look_through(tree)), "acme/rocket", "main");
        let only_config = list(&GitTree { tree: forms[..1].to_vec(), truncated: true, ..Default::default() });
        assert!(!only_config[5].present);
        assert!(only_config.iter().all(|item| item.name != "Security policy"));
        let both = list(&GitTree { tree: forms.to_vec(), ..Default::default() });
        assert!(both[5].present);
        assert_eq!((both[7].name, both[7].present), ("Security policy", false));
    }
}
