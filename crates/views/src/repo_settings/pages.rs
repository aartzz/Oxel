//! The website of a repository (GitHub Pages). What publishes, moves or takes it away asks first and
//! says who will see what.

use github::{
    editing::Branch,
    site::{Build, Health, Site, Source},
};
use gpui_kit::{prelude::*, *};
use sync::{
    Want,
    automation::Change,
    editing,
    hooks::HookChange,
    site::{self, From, Setup, SiteChange},
};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, DropdownMenu, Input, InputState, Octicon, PopupMenuItem, Switch,
    color, octicon, time,
};

use super::{
    direct::{Sends, Sent, send},
    environments::field,
    meta,
    values::ask,
};
use crate::{
    bits::{hstack, strong, tag, vstack},
    hub,
    insights::{Part, Tries, card, missing, scrolled, start},
    repos::{small_note, trouble},
};

const FOLDERS: [&str; 2] = ["/", "/docs"];

fn in_words(from: &From) -> String {
    match from {
        From::Workflow => "what a workflow in GitHub Actions uploads".into(),
        From::Branch(Source { branch, path }) if path == "/docs" => format!("the folder /docs of the branch {branch}"),
        From::Branch(Source { branch, .. }) => format!("everything in the branch {branch}"),
    }
}

/// Who can open the site. `None` as long as GitHub hasn't said what kind of repository this is.
fn audience(private: Option<bool>) -> String {
    match private {
        Some(false) => "Everybody on the internet can open the site.".into(),
        Some(true) => {
            "This repository is private, but its site is not: everybody on the internet can open it, without \
                       an account. Only organizations with GitHub Enterprise Cloud can keep a site to themselves, and \
                       choose that on github.com."
                .into()
        }
        None => "Everybody on the internet can open the site, also if the repository is private.".into(),
    }
}

/// What stays behind when a domain no longer belongs to the site.
fn left_behind(domain: &str) -> String {
    format!(
        "Remove the DNS entry of {domain} too. As long as it points to GitHub, somebody else may be able to put their \
         own site there."
    )
}

/// The title, what follows, and the button. `None` if it needs no question.
fn question(before: &Setup, after: &Setup, private: Option<bool>) -> Option<(String, Vec<String>, &'static str)> {
    if before.from != after.from {
        let lines = vec![format!("The site shows {} from now on.", in_words(&after.from)), audience(private)];
        return Some(("Publish from somewhere else?".into(), lines, "Change the source"));
    }
    match (&before.domain, &after.domain) {
        (was, Some(new)) if was.as_ref() != Some(new) => {
            let mut lines = vec![
                format!("The site moves to {new}, and its older address leads there."),
                format!("Until the DNS entry of {new} points to GitHub, visitors find nothing."),
                "It may answer without https until GitHub has a certificate for it. Turn “Only https” on again then."
                    .into(),
            ];
            if matches!(before.from, From::Branch(_)) {
                lines.push("GitHub may add a commit with a file CNAME to the branch.".into());
            }
            lines.extend(was.as_deref().map(left_behind));
            return Some((format!("Move the site to {new}?"), lines, "Use this domain"));
        }
        (Some(was), None) => {
            let lines =
                vec![format!("Links to {was} stop working. The site is under github.io again."), left_behind(was)];
            return Some((format!("Take {was} away from the site?"), lines, "Remove the domain"));
        }
        _ => {}
    }
    (before.https && !after.https).then(|| {
        let lines = vec![
            "The site can then be opened without encryption. Others in the same network can read what visitors see, and \
             change it."
                .into(),
        ];
        ("Allow the site without https?".into(), lines, "Turn it off")
    })
}

pub(super) struct Pages {
    account: u64,
    repo: String,
    /// What was chosen here and isn't saved.
    from: Option<From>,
    domain: Entity<InputState>,
    /// The domain as GitHub last said it, empty for none.
    known: String,
    /// It isn't in the field yet.
    unshown: bool,
    sent: Sent,
    /// `sent` is about building again, so it shows there.
    building: bool,
    tries: Tries,
}

impl Pages {
    pub fn new(account: u64, repo: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let domain = field("www.example.com", String::new(), window, cx);
        let (known, tries) = (String::new(), Tries::default());
        let mut this =
            Self { account, repo, from: None, domain, known, unshown: false, sent: Sent::Idle, building: false, tries };
        start(&mut this, cx);
        this
    }

    /// `None` before GitHub answered, `Some(None)` if nothing is published.
    fn site(&self, cx: &App) -> Option<Option<Site>> {
        hub(cx).read(cx).saved::<Option<Site>>(self.account, &site::site(&self.repo)).map(|site| (*site).clone())
    }

    fn private(&self, cx: &App) -> Option<bool> {
        meta(self.account, &self.repo, cx).map(|meta| meta.private)
    }

    fn change(&self, change: SiteChange) -> Change {
        Change::Hook { repo: self.repo.clone(), change: HookChange::Site(change) }
    }

    /// Asks if something follows from it, and saves.
    fn save(&mut self, before: Setup, after: Setup, window: &mut Window, cx: &mut Context<Self>) {
        self.building = false;
        let asks = question(&before, &after, self.private(cx));
        let change = self.change(SiteChange::Save { before, after });
        let Some((title, lines, yes)) = asks else {
            return send(self, self.account, change, "Saved", |_, _, _| {}, cx);
        };
        let view = cx.weak_entity();
        let then = Box::new(move |cx: &mut App| {
            let _ = view.update(cx, |this, cx| {
                this.from = None;
                this.sent = Sent::Idle;
                cx.notify();
            });
        });
        ask(title, lines, yes, self.account, change, Some(then), window, cx);
    }

    /// Where the site comes from: what was chosen, else what GitHub says, else the default branch.
    fn chosen(&self, site: Option<&Site>, cx: &App) -> From {
        let main = || {
            let meta = meta(self.account, &self.repo, cx);
            let branch = meta.map(|meta| meta.default_branch.clone()).unwrap_or_default();
            From::Branch(Source { branch, path: "/".into() })
        };
        self.from.clone().or_else(|| site.map(|site| Setup::of(site).from)).unwrap_or_else(main)
    }

    fn menu(
        &self,
        name: &'static str,
        label: String,
        options: Vec<(String, From)>,
        now: &From,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let (view, now) = (cx.weak_entity(), now.clone());
        let button = Button::new(name).accessibility_label(format!("{name}: {label}")).label(label);
        button.dropdown_caret(true).dropdown_menu(move |menu, _, _| {
            options.iter().fold(menu.scrollable(true).max_h(px(320.)), |menu, (label, from)| {
                let (view, from) = (view.clone(), from.clone());
                let item = PopupMenuItem::new(label.clone()).checked(from == now);
                menu.item(item.on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.from = Some(from.clone());
                        cx.notify();
                    });
                }))
            })
        })
    }

    fn source(&self, site: Option<&Site>, cx: &mut Context<Self>) -> Div {
        let from = self.chosen(site, cx);
        let default = From::Branch(Source {
            branch: meta(self.account, &self.repo, cx).map(|meta| meta.default_branch.clone()).unwrap_or_default(),
            path: "/".into(),
        });
        let branch = if matches!(from, From::Branch(_)) { from.clone() } else { default };
        let kinds = vec![("A branch".to_string(), branch), ("A workflow in GitHub Actions".into(), From::Workflow)];
        let kind = kinds[usize::from(from == From::Workflow)].0.clone();
        let mut row = hstack(8.).flex_wrap().child(self.menu("Published from", kind, kinds, &from, cx));
        if let From::Branch(Source { branch, path }) = &from {
            let key = editing::branches(&self.repo).key();
            let known: Vec<Branch> = hub(cx).read(cx).store.list(self.account, &key).ok().flatten().unwrap_or_default();
            let to = |branch: &str, path: &str| From::Branch(Source { branch: branch.into(), path: path.into() });
            let branches = known.iter().map(|one| (one.name.clone(), to(&one.name, path))).collect();
            let folders = FOLDERS.iter().map(|folder| (folder.to_string(), to(branch, folder))).collect();
            let label = if branch.is_empty() { "Choose a branch".into() } else { branch.clone() };
            row = row.child(self.menu("Branch", label, branches, &from, cx));
            row = row.child(self.menu("Folder", path.clone(), folders, &from, cx));
        }
        let unnamed = matches!(&from, From::Branch(source) if source.branch.is_empty());
        let note = (from == From::Workflow).then(|| {
            small_note("The workflow uploads the site with actions/upload-pages-artifact and actions/deploy-pages.", cx)
        });
        if let Some(site) = site {
            let before = Setup::of(site);
            let same = before.from == from;
            let save = Button::new("pages-source").label("Change the source").disabled(same || unnamed);
            let save = save.on_click(cx.listener(move |this, _, window, cx| {
                let after = Setup { from: from.clone(), ..before.clone() };
                this.save(before.clone(), after, window, cx);
            }));
            let about = "GitHub builds the site again when something changes there.";
            return card("Source", about, cx).child(row).children(note).child(hstack(0.).child(save));
        }
        let publish = Button::new("pages-publish").primary().label("Publish").disabled(unnamed);
        let publish = publish.on_click(cx.listener(move |this, _, window, cx| {
            let lines = vec![format!("The site shows {}.", in_words(&from)), audience(this.private(cx))];
            let (view, change) = (cx.weak_entity(), this.change(SiteChange::Publish(from.clone())));
            let then = Box::new(move |cx: &mut App| {
                let _ = view.update(cx, |this, _| this.from = None);
            });
            let title = format!("Publish a site from {}?", this.repo);
            ask(title, lines, "Publish", this.account, change, Some(then), window, cx);
        }));
        let about = "There is none yet. GitHub can make one from the files here.";
        let who = small_note(audience(self.private(cx)), cx);
        card("Website", about, cx).child(row).children(note).child(who).child(hstack(0.).child(publish))
    }

    fn state(&self, site: &Site, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let (state, hex) = match site.status.as_deref() {
            Some("built") => ("Published", p.fg_success),
            Some("building") => ("Being built", p.fg_attention),
            Some("errored") => ("The last build failed", p.fg_danger),
            _ => ("Nothing built yet", p.fg_muted),
        };
        let who = if site.public { "Everybody on the internet" } else { "Only people who can read the repository" };
        let url = site.html_url.clone().unwrap_or_default();
        let account = self.account;
        let visit = (!url.is_empty()).then(|| {
            let open = url.clone();
            let visit = Button::new("pages-visit").icon(Octicon::LinkExternal).label("Visit site");
            visit.on_click(move |_, _, cx| crate::open_link(account, &open, false, cx))
        });
        let domain = site.cname.clone().filter(|name| !name.is_empty());
        let mut lines = vec!["The site is gone at once, for everybody. Links to it stop working.".to_string()];
        lines.push("The files stay in the repository, and you can publish them again.".into());
        lines.extend(domain.as_deref().map(left_behind));
        let (change, title) =
            (self.change(SiteChange::Unpublish), format!("Take the site of {} off the internet?", self.repo));
        let away = Button::new("pages-unpublish").danger().label("Unpublish").on_click(move |_, window, cx| {
            ask(title.clone(), lines.clone(), "Unpublish", account, change.clone(), None, window, cx);
        });
        let top = hstack(8.).flex_wrap().child(strong(url)).child(tag(state, hex, hex).flex_none());
        card("Website", format!("{who} can open it."), cx)
            .child(top)
            .child(hstack(8.).flex_wrap().children(visit).child(away))
    }

    fn address(&self, site: &Site, cx: &mut Context<Self>) -> Div {
        let before = Setup::of(site);
        let typed = self.domain.read(cx).value().trim().to_string();
        let same = typed == self.known;
        let wrong = site::domain_trouble(&typed).filter(|_| !typed.is_empty() && !same);
        let label = if typed.is_empty() && !same { "Remove the domain" } else { "Use this domain" };
        let save = Button::new("pages-domain").label(label).disabled(same || wrong.is_some());
        let now = before.clone();
        let save = save.on_click(cx.listener(move |this, _, window, cx| {
            let after = Setup { domain: Some(typed.clone()).filter(|name| !name.is_empty()), ..now.clone() };
            this.save(now.clone(), after, window, cx);
        }));
        let owner = self.repo.split('/').next().unwrap_or_default().to_lowercase();
        let help = format!(
            "www.example.com needs a CNAME entry that points to {owner}.github.io. example.com needs A entries for \
             185.199.108.153, 185.199.109.153, 185.199.110.153 and 185.199.111.153."
        );
        let checked = before.domain.as_deref().map(|domain| self.check(domain, cx));
        let https = Switch::new("pages-https").accessibility_label("Only https").checked(before.https);
        let https = https.disabled(self.sent.busy()).on_click(cx.listener(move |this, on: &bool, window, cx| {
            let after = Setup { https: *on, ..before.clone() };
            this.save(before.clone(), after, window, cx);
        }));
        let certificate = site.https_certificate.as_ref().map(|one| {
            let until = one.expires_at.as_deref().and_then(time::day).map(|day| format!(", until {day}"));
            format!(" {}{}.", one.description.trim_end_matches('.'), until.unwrap_or_default())
        });
        let about = format!("Who comes without encryption is sent to https.{}", certificate.unwrap_or_default());
        let words = vstack(2.).flex_1().min_w_0().child(strong("Only https")).child(small_note(about, cx));
        card("Address", "A domain of your own, or empty for the one under github.io.", cx)
            .child(Input::new(&self.domain).aria_label("Own domain"))
            .children(wrong.map(|why| trouble(why, cx)))
            .child(small_note(help, cx))
            .child(hstack(0.).child(save))
            .children(checked)
            .child(hstack(16.).child(words).child(https))
            .children(self.sent.shown(cx).filter(|_| !self.building))
    }

    /// Whether the DNS entries lead to GitHub.
    fn check(&self, domain: &str, cx: &mut Context<Self>) -> Div {
        let (p, want) = (cx.palette(), site::health(&self.repo));
        let state = hub(cx).read(cx).engine.page_state(self.account, &want.key());
        let health = hub(cx).read(cx).saved::<Health>(self.account, &want);
        // It may still be about the domain from before.
        let found = health.and_then(|health| health.domain.clone()).filter(|one| one.host.eq_ignore_ascii_case(domain));
        let (icon, hex, words) = match found {
            _ if state.loading => (Octicon::Dot, p.fg_muted, "Looking the domain up…".to_string()),
            Some(one) if one.is_valid => (Octicon::Check, p.fg_success, format!("{domain} leads to GitHub.")),
            Some(one) => {
                let why = [one.reason, one.https_error, one.caa_error].into_iter().flatten().next();
                let why = why.map(|why| format!(" GitHub says: {why}")).unwrap_or_default();
                (Octicon::Alert, p.fg_attention, format!("{domain} doesn't lead to GitHub yet.{why}"))
            }
            None => (Octicon::Dot, p.fg_muted, "GitHub hasn't looked the domain up yet.".into()),
        };
        let (account, repo) = (self.account, self.repo.clone());
        let again = Button::new("pages-check").label("Check again").loading(state.loading);
        let again = again.on_click(cx.listener(move |this, _, _, cx| {
            this.tries.clear();
            super::values::renew(account, vec![site::health(&repo)], cx);
            cx.notify();
        }));
        let words = div().flex_1().min_w_0().child(words);
        hstack(8.).child(octicon(icon, hex).flex_none()).child(words).child(again)
    }

    fn builds(&self, cx: &mut Context<Self>) -> AnyElement {
        let want = site::builds(&self.repo);
        let Some(builds) = hub(cx).read(cx).saved::<Vec<Build>>(self.account, &want) else {
            return missing(self, &want, "GitHub doesn't say what it built.", cx);
        };
        let (p, now) = (cx.palette(), time::now());
        let rows: Vec<_> = builds
            .iter()
            .map(|build| {
                let (icon, hex, words) = match build.status.as_str() {
                    "built" => (Octicon::Check, p.fg_success, "Built"),
                    "errored" => (Octicon::X, p.fg_danger, "Failed"),
                    _ => (Octicon::Dot, p.fg_attention, "Under way"),
                };
                let commit: String = build.commit.iter().flat_map(|id| id.chars().take(7)).collect();
                let about = format!("{commit} · {}", time::ago(&build.created_at, now));
                let words =
                    vstack(2.).flex_1().min_w_0().child(hstack(8.).child(strong(words)).child(small_note(about, cx)));
                let words = words.children(build.error.message.clone().map(|why| small_note(why, cx)));
                let row = hstack(12.).py(px(8.)).border_t_1().border_color(color(p.border_muted));
                row.child(octicon(icon, hex).flex_none()).child(words)
            })
            .collect();
        let none = rows.is_empty().then(|| small_note("There are none yet.", cx));
        let again = Button::new("pages-build").label("Build again").disabled(self.sent.busy());
        let again = again.on_click(cx.listener(|this, _, _, cx| {
            this.building = true;
            let change = this.change(SiteChange::Build);
            send(this, this.account, change, "GitHub builds it again", |_, _, _| {}, cx);
        }));
        card("Last builds", "Each push to the source makes one.", cx)
            .children(none)
            .children(rows)
            .child(hstack(8.).flex_wrap().child(again).children(self.sent.shown(cx).filter(|_| self.building)))
            .into_any_element()
    }
}

impl Sends for Pages {
    fn sent(&mut self) -> &mut Sent {
        &mut self.sent
    }
}

impl Part for Pages {
    fn account(&self) -> u64 {
        self.account
    }

    fn fresh(&self) -> u64 {
        super::FRESH
    }

    fn wants(&self, cx: &App) -> Vec<Want> {
        let mut wants = vec![site::site(&self.repo), editing::branches(&self.repo)];
        if let Some(Some(site)) = self.site(cx) {
            let setup = Setup::of(&site);
            wants.extend(matches!(setup.from, From::Branch(_)).then(|| site::builds(&self.repo)));
            wants.extend(setup.domain.map(|_| site::health(&self.repo)));
        }
        wants
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some(site) = self.site(cx) {
            let theirs = site.and_then(|site| site.cname).unwrap_or_default();
            // What was typed stays, unless it is what GitHub has now.
            let typed = self.domain.read(cx).value().trim().to_string();
            self.unshown |= typed == self.known && theirs != self.known;
            self.known = theirs;
        }
        cx.notify();
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Pages {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.unshown) {
            let known = self.known.clone();
            self.domain.update(cx, |domain, cx| domain.set_value(known, window, cx));
        }
        let Some(site) = self.site(cx) else {
            return missing(self, &site::site(&self.repo), "GitHub doesn't offer websites here.", cx);
        };
        let Some(site) = site else {
            return scrolled("pages-settings", vstack(24.).child(self.source(None, cx)));
        };
        let builds = matches!(Setup::of(&site).from, From::Branch(_)).then(|| self.builds(cx));
        let body = vstack(24.).child(self.state(&site, cx)).child(self.source(Some(&site), cx));
        scrolled("pages-settings", body.child(self.address(&site, cx)).children(builds))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn setup(domain: Option<&str>, https: bool) -> Setup {
        let from = From::Branch(Source { branch: "main".into(), path: "/".into() });
        Setup { from, domain: domain.map(Into::into), https }
    }

    #[test]
    fn a_private_repository_is_told_that_its_site_is_not() {
        assert!(audience(Some(true)).contains("everybody on the internet"));
        assert!(audience(None).contains("also if the repository is private"));
        let before = setup(None, true);
        let after = Setup { from: From::Workflow, ..before.clone() };
        let (_, lines, _) = question(&before, &after, Some(true)).unwrap();
        assert!(lines.iter().any(|line| line.contains("is private, but its site is not")));
    }

    #[test]
    fn what_moves_or_loosens_asks_and_the_rest_does_not() {
        let asks = |a: &Setup, b: &Setup| question(a, b, Some(false)).map(|(_, lines, _)| lines.join(" "));
        let (none, one, two) = (setup(None, true), setup(Some("a.example"), true), setup(Some("b.example"), true));
        assert!(asks(&none, &one).unwrap().contains("DNS entry of a.example"));
        assert!(asks(&one, &two).unwrap().contains("Remove the DNS entry of a.example"));
        assert!(asks(&one, &none).unwrap().contains("Remove the DNS entry of a.example"));
        assert!(asks(&one, &setup(Some("a.example"), false)).unwrap().contains("without encryption"));
        assert_eq!(asks(&setup(None, false), &none), None, "https on");
        assert_eq!(asks(&one, &one), None);
    }
}
