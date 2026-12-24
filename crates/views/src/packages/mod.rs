//! Packages shared by the profile, repository and version history.
mod fate;
mod install;
mod list;
mod page;
mod tidy;

pub use list::PackageList;
pub use page::PackagePage;

use crate::{
    Route,
    bits::{heading, hstack, leads_to, vstack},
    hub,
    sign_in::SignInAgain,
};
use github::{
    models::User,
    packages::{Package, PackageKind},
};
use gpui_kit::{prelude::*, *};
use std::collections::HashSet;
use sync::{
    Priority, Want,
    packages::{self, Owner},
};
use ui::{ActiveLook, Button, ButtonVariants, Octicon, color, octicon};

/// Whether GitHub refused for want of the permission. An old refusal doesn't count after signing in again.
fn refused_scope(account: u64, key: &str, cx: &App) -> bool {
    let engine = &hub(cx).read(cx).engine;
    engine.has_scope(account, "read:packages") != Some(true) && engine.page_state(account, key).needs_scope
}

#[derive(Default)]
pub(crate) struct Requests {
    pub keys: HashSet<String>,
    pub denied: bool,
    pub errors: Vec<String>,
    pub loading: bool,
}

impl Requests {
    fn ask(&mut self, account: u64, want: Want, priority: Priority, age: u64, cx: &App) {
        if !self.denied && self.keys.insert(want.key()) {
            hub(cx).read(cx).engine.want(account, want, priority, age);
        }
    }

    fn owner(&mut self, account: u64, login: &str, org: Option<bool>, age: u64, cx: &App) -> Option<Owner> {
        let hub = hub(cx).read(cx);
        self.errors.clear();
        self.loading = false;
        self.denied = hub.engine.has_scope(account, "read:packages") == Some(false)
            || self.keys.iter().any(|k| refused_scope(account, k, cx));
        if self.denied {
            return None;
        }
        let viewer = hub.account(account).map_or("", |a| a.login.as_str());
        if let Some(org) = org {
            return Some(Owner::new(login, org, viewer));
        }
        let want = packages::account(login);
        if refused_scope(account, &want.key(), cx) {
            self.denied = true;
            return None;
        }
        let Some(user) = hub.saved::<User>(account, &want) else {
            self.ask(account, want.clone(), Priority::Now, age, cx);
            self.missing(account, &want, login, cx);
            return None;
        };
        Some(Owner::new(login, user.kind == "Organization", viewer))
    }

    fn missing(&mut self, account: u64, want: &Want, label: &str, cx: &App) {
        let state = hub(cx).read(cx).engine.page_state(account, &want.key());
        if let Some(error) = state.error {
            self.errors.push(format!("{label} · {error}"))
        } else {
            self.loading = true
        }
    }

    pub fn lists(
        &mut self,
        account: u64,
        login: &str,
        org: Option<bool>,
        repo: Option<&str>,
        age: u64,
        cx: &App,
    ) -> Vec<Package> {
        let Some(owner) = self.owner(account, login, org, age, cx) else { return vec![] };
        let hub = hub(cx).read(cx);
        let wants = PackageKind::ALL.map(|kind| (kind, packages::list(&owner, kind)));
        if wants.iter().any(|(_, w)| refused_scope(account, &w.key(), cx)) {
            self.denied = true;
            return vec![];
        }
        let mut rows = vec![];
        for (kind, want) in wants {
            self.ask(account, want.clone(), Priority::Background, age, cx);
            if let Ok(Some(list)) = hub.store.list::<Package>(account, &want.key()) {
                rows.extend(list.into_iter().filter(|p| {
                    repo.is_none_or(|r| {
                        p.repository.as_ref().is_some_and(|link| link.full_name.eq_ignore_ascii_case(r))
                    })
                }));
            } else {
                self.missing(account, &want, kind.name(), cx)
            }
        }
        rows.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        rows
    }
}

fn permission() -> Div {
    vstack(12.)
        .items_center()
        .p(px(24.))
        .child(heading("Permission to read packages"))
        .child("Oxel needs read:packages to show packages and their versions.")
        .child(
            Button::new("packages-sign-in")
                .primary()
                .label("Sign in again")
                .on_click(|_, window, cx| window.dispatch_action(Box::new(SignInAgain::default()), cx)),
        )
}

pub(crate) fn link(account: u64, login: &str, p: &Package, cx: &App) -> Div {
    let palette = cx.palette();
    let route = Route::Package {
        owner: login.into(),
        repo: p.repository.as_ref().and_then(|r| r.full_name.split_once('/')).map(|(_, short)| short.into()),
        kind: p.package_type,
        name: p.name.clone(),
    };
    hstack(8.).child(octicon(Octicon::Package, palette.fg_muted)).child(
        leads_to(div().id(("package", p.id)), account, route)
            .truncate()
            .text_color(color(palette.fg_link))
            .hover(|s| s.underline())
            .child(p.name.clone()),
    )
}

fn repository(account: u64, p: &Package, cx: &App) -> Option<Stateful<Div>> {
    let repo = p.repository.as_ref()?.full_name.clone();
    Some(
        leads_to(div().id(("repository", p.id)), account, Route::Repo(repo.clone()))
            .text_color(color(cx.palette().fg_link))
            .hover(|s| s.underline())
            .child(repo),
    )
}

#[cfg(test)]
mod tests {
    use super::{Owner, PackageKind, PackageList, PackagePage, Want, hub, packages};
    use gpui_kit::{Render, TestAppContext};
    use packages::PackageAt;
    use serde_json::json;

    #[gpui_kit::test]
    fn a_repository_and_its_image_open_from_saved_pages(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        crate::code::testing::install(dir.path(), cx);
        let at =
            PackageAt { owner: Owner::Org("moonbase".into()), kind: PackageKind::Container, name: "cli/base".into() };
        cx.update(|cx| {
            let store = &hub(cx).read(cx).store;
            let save = |want: Want, value: serde_json::Value| {
                store.save_page(1, &want.key(), &value.to_string(), None, None).unwrap()
            };
            let image = json!({
                "name": "cli/base", "package_type": "container", "repository": {"full_name": "Moonbase/CLI"},
                "visibility": "public", "version_count": 1
            });
            save(packages::account("moonbase"), json!({"id":2,"login":"moonbase","type":"Organization"}));
            save(packages::list(&at.owner, at.kind), json!([image,{"name":"other"}]));
            save(packages::package(&at), image);
            save(
                packages::versions(&at),
                json!([{"name":"sha256:123abc","metadata":{"container":{"tags":["latest"]}}}]),
            );
            save(sync::code::readme("Moonbase/CLI", ""), json!("README"));
        });
        let list = cx.add_window(|window, cx| {
            PackageList::new(1, "moonbase".into(), Some("moonbase/cli".into()), None, window, cx)
        });
        list.update(cx, |view, window, cx| {
            assert_eq!(view.packages.len(), 1);
            assert_eq!(view.packages[0].name, "cli/base");
            let _ = view.render(window, cx);
        })
        .unwrap();
        let page =
            cx.add_window(|_, cx| PackagePage::new(1, "moonbase".into(), Some("cli".into()), at.kind, at.name, cx));
        page.update(cx, |view, window, cx| {
            assert_eq!(view.versions[0].tags().unwrap(), ["latest"]);
            let _ = view.render(window, cx);
        })
        .unwrap();
    }
}
