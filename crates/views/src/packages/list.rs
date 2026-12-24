//! The same list on a profile and in a repository.
use super::{Requests, fate, link, permission, repository};
use crate::{
    Page,
    bits::{heading, hstack, page_column, subheading, tag, vstack},
    hub,
};
use github::packages::{Package, PackageKind};
use gpui_kit::{prelude::*, *};
use sync::{
    package_fate::{self, PackageFate},
    packages::{Owner, PackageAt},
};
use ui::{
    ActiveLook, Button, DropdownMenu, Input, InputEvent, InputState, Octicon, PopupMenuItem, color, octicon, time,
};

pub struct PackageList {
    account: u64,
    login: String,
    repo: Option<String>,
    org: Option<bool>,
    requests: Requests,
    pub(super) packages: Vec<Package>,
    /// Packages of this owner that Oxel deleted.
    gone: Vec<PackageAt>,
    filter: Entity<InputState>,
    kind: &'static str,
    visibility: &'static str,
    focus: FocusHandle,
}

impl PackageList {
    pub fn new(
        account: u64,
        login: String,
        repo: Option<String>,
        org: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Find a package…"));
        cx.subscribe(&filter, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify()
            }
        })
        .detach();
        cx.subscribe(&hub(cx).clone(), |this: &mut Self, _, change: &store::Change, cx| {
            if let store::Change::Page(id, key) = change
                && *id == this.account
                && this.requests.keys.contains(key)
            {
                this.reload(cx)
            }
        })
        .detach();
        let mut this = Self {
            account,
            login,
            repo,
            org,
            requests: Requests::default(),
            packages: vec![],
            gone: vec![],
            filter,
            kind: "All",
            visibility: "All",
            focus: cx.focus_handle(),
        };
        this.reload(cx);
        this
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.packages = self.requests.lists(self.account, &self.login, self.org, self.repo.as_deref(), 60, cx);
        let gone = package_fate::deleted_packages(&hub(cx).read(cx).store, self.account);
        let ours = |at: &PackageAt| match &at.owner {
            Owner::Me => {
                hub(cx).read(cx).account(self.account).is_some_and(|a| a.login.eq_ignore_ascii_case(&self.login))
            }
            Owner::User(login) | Owner::Org(login) => login.eq_ignore_ascii_case(&self.login),
        };
        // It isn't known any more which repository they were in.
        self.gone = gone.into_iter().map(|gone| gone.at).filter(|at| self.repo.is_none() && ours(at)).collect();
        cx.notify();
    }

    fn menu(&self, kind: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let (title, now) = if kind { ("Type", self.kind) } else { ("Visibility", self.visibility) };
        let view = cx.weak_entity();
        Button::new(title).label(if now == "All" { title } else { now }).dropdown_caret(true).dropdown_menu(
            move |mut menu, _, _| {
                let kinds = PackageKind::ALL.map(PackageKind::name);
                let choices: &[_] = if kind { &kinds } else { &["Public", "Private", "Internal"] };
                for name in std::iter::once("All").chain(choices.iter().copied()) {
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(name).checked(now == name).on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            if kind {
                                this.kind = name
                            } else {
                                this.visibility = name
                            }
                            cx.notify();
                        });
                    }));
                }
                menu
            },
        )
    }

    /// What Oxel deleted and GitHub still keeps. GitHub has no list of these.
    fn bin(&self, cx: &App) -> Option<Div> {
        let muted = color(cx.palette().fg_muted);
        let row = |(i, at): (usize, &PackageAt)| {
            let (account, at) = (self.account, at.clone());
            let words = format!("{} · {}", at.name, at.kind.name());
            let back = Button::new(("package-back", i)).small().label("Restore").on_click(move |_, window, cx| {
                let fate = PackageFate::Restore { version: None };
                let url = format!("https://github.com/{}", at_owner(&at, account, cx));
                fate::open(account, at.clone(), fate, String::new(), url, window, cx);
            });
            hstack(12.).py(px(8.)).child(div().flex_1().min_w_0().truncate().child(words)).child(back)
        };
        let note = format!("Deleted with Oxel. GitHub keeps them for {} days.", package_fate::KEPT_DAYS);
        (!self.gone.is_empty()).then(|| {
            vstack(4.)
                .py(px(20.))
                .child(subheading("Deleted packages"))
                .child(div().text_size(px(12.)).text_color(muted).child(note))
                .children(self.gone.iter().enumerate().map(row))
        })
    }

    fn row(&self, p: &Package, cx: &App) -> Div {
        let colors = cx.palette();
        let changed = if p.created_at == p.updated_at { "Published" } else { "Updated" };
        let visibility = if p.visibility == "private" { "Private" } else { "Internal" };
        vstack(8.)
            .py(px(20.))
            .border_b_1()
            .border_color(color(colors.border_muted))
            .child(
                hstack(8.)
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(link(self.account, &self.login, p, cx))
                    .when(p.visibility != "public", |d| {
                        d.child(tag(visibility, colors.fg_muted, colors.border_default))
                    }),
            )
            .child(
                hstack(12.)
                    .flex_wrap()
                    .text_size(px(12.))
                    .text_color(color(colors.fg_muted))
                    .child(p.package_type.name())
                    .child(format!("{changed} {}", time::ago(&p.updated_at, time::now())))
                    .children(repository(self.account, p, cx))
                    .child(if p.version_count == 1 {
                        "1 version".into()
                    } else {
                        format!("{} versions", p.version_count)
                    }),
            )
    }
}

/// Where github.com lists the packages of this one's owner.
fn at_owner(at: &PackageAt, account: u64, cx: &App) -> String {
    let login = match &at.owner {
        Owner::Me => hub(cx).read(cx).account(account).map(|a| a.login.clone()).unwrap_or_default(),
        Owner::User(login) | Owner::Org(login) => login.clone(),
    };
    format!("{login}?tab=packages")
}

impl Focusable for PackageList {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl Page for PackageList {
    fn title(&self, _: &App) -> SharedString {
        format!("Packages · {}", self.repo.as_ref().unwrap_or(&self.login)).into()
    }
    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Package, cx.palette().fg_muted)
    }
}
impl Render for PackageList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let root = vstack(12.).id("packages").track_focus(&self.focus).size_full();
        if self.requests.denied {
            return root.child(permission());
        }
        let words = self.filter.read(cx).value().to_lowercase();
        let mut rows = vstack(0.).id("package-rows").flex_1().min_h_0().overflow_y_scroll();
        let mut any = false;
        for package in &self.packages {
            if self.kind != "All" && self.kind != package.package_type.name()
                || self.visibility != "All" && !self.visibility.eq_ignore_ascii_case(&package.visibility)
            {
                continue;
            }
            let text =
                format!("{} {}", package.name, package.repository.as_ref().map_or("", |r| &r.full_name)).to_lowercase();
            if words.split_whitespace().all(|word| text.contains(word)) {
                rows = rows.child(self.row(package, cx));
                any = true
            }
        }
        if self.requests.loading {
            rows = rows.child("Loading packages…")
        } else if !any && self.requests.errors.is_empty() {
            rows = rows.child(if self.packages.is_empty() {
                "No packages have been published here."
            } else {
                "No packages match these filters."
            })
        }
        rows = rows.children(self.bin(cx));
        let bar = hstack(8.)
            .pb(px(16.))
            .border_b_1()
            .border_color(color(p.border_default))
            .child(div().flex_1().min_w_0().child(
                Input::new(&self.filter).prefix(octicon(Octicon::Search, p.fg_muted)).aria_label("Find a package"),
            ))
            .child(self.menu(true, cx))
            .child(self.menu(false, cx));
        let body = vstack(8.).size_full().child(bar).children(self.requests.errors.iter().cloned()).child(rows);
        if self.repo.is_some() {
            root.child(
                page_column(window)
                    .h_full()
                    .py(px(24.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(heading("Packages"))
                    .child(body),
            )
        } else {
            root.child(body)
        }
    }
}
