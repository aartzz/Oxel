//! Form for creating a draft advisory, reporting a vulnerability, or editing an existing advisory.

use github::{models::Repository, security::Advisory};
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{
    Action, Priority,
    advisories::{AdvisoryChange, Affected, Draft},
    code, security as wants,
};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, DropdownMenu, Input, InputEvent, InputState, Octicon,
    PopupMenuItem, Selectable, Textarea, TextareaState, color,
};

use super::{
    cvss::{AttackComplexity, AttackVector, Cvss31, Impact, PrivilegesRequired, Scope, UserInteraction},
    severity_tag,
};
use crate::{
    How, Page, Route,
    bits::{heading, hstack, page_column, strong, vstack},
    hub,
    insights::boxed,
    repos::{field_label, outcome, small_note, trouble},
    route::SecurityTab,
};

const ECOSYSTEMS: [&str; 9] = ["npm", "pip", "rust", "go", "maven", "rubygems", "nuget", "composer", "actions"];
const SEVERITIES: [(&str, &str); 4] =
    [("low", "Low"), ("medium", "Medium"), ("high", "High"), ("critical", "Critical")];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SeverityMode {
    Simple,
    Cvss,
}

struct ProductRow {
    ecosystem: String,
    package: Entity<InputState>,
    range: Entity<InputState>,
    patched: Entity<InputState>,
}

/// Parses a comma-separated list of CWE identifiers such as `"CWE-79, CWE-89"`.
pub(super) fn parse_cwes(text: &str) -> Vec<String> {
    text.split(',').map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_ascii_uppercase()).collect()
}

pub struct AdvisoryFormPage {
    account: u64,
    repo: String,
    /// When `Some`, this form edits an existing advisory instead of creating or reporting one.
    editing_ghsa: Option<String>,
    /// `None` until GitHub said so: it decides between a draft and a report.
    is_admin: Option<bool>,
    /// The products and the severity of an advisory that is edited. They're only sent if they changed.
    before: Option<(Vec<Affected>, (String, String))>,
    title: Entity<InputState>,
    description: Entity<TextareaState>,
    products: Vec<ProductRow>,
    severity_mode: SeverityMode,
    severity: String,
    cvss: Cvss31,
    cwes: Entity<InputState>,
    asked: Option<u64>,
    error: Option<String>,
    focus: FocusHandle,
}

impl AdvisoryFormPage {
    pub fn new(
        account: u64,
        repo: String,
        existing: Option<&Advisory>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let is_admin =
            hub(cx).read(cx).saved::<Repository>(account, &code::repository(&repo)).map(|r| r.permissions.admin);

        let init_title = existing.map(|a| a.summary.clone()).unwrap_or_default();
        let init_desc = existing.map(|a| a.description.clone()).unwrap_or_default();
        let init_cwes = existing
            .map(|a| a.cwes.iter().map(|c| c.cwe_id.as_str()).collect::<Vec<_>>().join(", "))
            .unwrap_or_default();

        let title = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Short summary of the vulnerability").default_value(init_title)
        });
        let description = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(6, 20)
                .placeholder("Details, impact, and steps to reproduce")
                .default_value(init_desc)
        });
        let cwes = cx.new(|cx| InputState::new(window, cx).placeholder("CWE-79, CWE-89").default_value(init_cwes));

        cx.subscribe(&title, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&description, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();

        let (severity_mode, severity, cvss) = match existing {
            Some(adv) => match adv.cvss.vector_string.as_deref().and_then(Cvss31::parse) {
                Some(parsed) => (SeverityMode::Cvss, String::new(), parsed),
                None => (
                    SeverityMode::Simple,
                    adv.severity.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| "medium".into()),
                    Cvss31::default(),
                ),
            },
            None => (SeverityMode::Simple, "medium".into(), Cvss31::default()),
        };

        let mut products = Vec::new();
        if let Some(adv) = existing {
            for v in &adv.vulnerabilities {
                let eco = if v.package.ecosystem.is_empty() { "npm".into() } else { v.package.ecosystem.clone() };
                let patched =
                    v.first_patched_version.clone().or_else(|| v.patched_versions.clone()).unwrap_or_default();
                products.push(make_product_row(
                    eco,
                    v.package.name.clone(),
                    v.vulnerable_version_range.clone(),
                    patched,
                    window,
                    cx,
                ));
            }
        }
        if products.is_empty() {
            products.push(make_product_row("npm".into(), String::new(), String::new(), String::new(), window, cx));
        }

        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| match change {
            Change::Outbox(acc) if *acc == this.account => this.check_outcome(cx),
            Change::Page(acc, key) if *acc == this.account && *key == code::repository(&this.repo).key() => {
                if let Some(r) = hub(cx).read(cx).saved::<Repository>(this.account, &code::repository(&this.repo)) {
                    this.is_admin = Some(r.permissions.admin);
                    cx.notify();
                }
            }
            _ => {}
        })
        .detach();

        hub(cx).read(cx).engine.want(account, code::repository(&repo), Priority::Now, super::FRESH);

        let mut this = Self {
            account,
            repo,
            editing_ghsa: existing.map(|a| a.ghsa_id.clone()),
            is_admin,
            before: None,
            title,
            description,
            products,
            severity_mode,
            severity,
            cvss,
            cwes,
            asked: None,
            error: None,
            focus: cx.focus_handle(),
        };
        this.before = existing.map(|_| (this.affected(cx), this.severity_sent()));
        this
    }

    fn is_ready(&self, cx: &App) -> bool {
        self.is_admin.is_some()
            && !self.title.read(cx).value().trim().is_empty()
            && !self.description.read(cx).value().trim().is_empty()
    }

    fn affected(&self, cx: &App) -> Vec<Affected> {
        self.products
            .iter()
            .filter_map(|row| {
                let package = row.package.read(cx).value().trim().to_string();
                let range = row.range.read(cx).value().trim().to_string();
                let patched = row.patched.read(cx).value().trim().to_string();
                if package.is_empty() && range.is_empty() && patched.is_empty() {
                    return None;
                }
                Some(Affected { ecosystem: row.ecosystem.clone(), package, range, patched })
            })
            .collect()
    }

    /// The severity by its name, or else the vector.
    fn severity_sent(&self) -> (String, String) {
        match self.severity_mode {
            SeverityMode::Simple => (self.severity.clone(), String::new()),
            SeverityMode::Cvss => (String::new(), self.cvss.vector()),
        }
    }

    /// An advisory can have a vector that this form doesn't know, such as one of CVSS 4. It stays
    /// unless the user chose something else.
    fn build_draft(&self, cx: &App) -> Draft {
        let (affected, severity) = (self.affected(cx), self.severity_sent());
        let before = self.before.as_ref();
        let affected = before.is_none_or(|b| b.0 != affected).then_some(affected);
        let (severity, vector) = if before.is_some_and(|b| b.1 == severity) { Default::default() } else { severity };
        Draft {
            summary: self.title.read(cx).value().trim().to_string(),
            description: self.description.read(cx).value().trim().to_string(),
            severity,
            vector,
            cwes: parse_cwes(&self.cwes.read(cx).value()),
            affected,
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.asked.is_some() || !self.is_ready(cx) {
            return;
        }
        let draft = self.build_draft(cx);
        let (ghsa, change) = match &self.editing_ghsa {
            Some(ghsa) => (ghsa.clone(), AdvisoryChange::Edit(draft)),
            None if self.is_admin == Some(true) => (String::new(), AdvisoryChange::Create(draft)),
            None => (String::new(), AdvisoryChange::Report(draft)),
        };
        let action = Action::Advisory { repo: self.repo.clone(), ghsa, change };
        match hub(cx).read(cx).engine.create(self.account, action) {
            Ok(id) => (self.asked, self.error) = (Some(id), None),
            Err(e) => self.error = Some(e.to_string()),
        }
        cx.notify();
    }

    fn check_outcome(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.asked else { return };
        if let Some(res) = outcome(self.account, id, cx) {
            self.asked = None;
            match res {
                Ok(_) => self.finish_success(cx),
                Err(why) => self.error = Some(why),
            }
            cx.notify();
            return;
        }
        // `Edit` succeeds without saving `created:<id>`, so disappearance from the outbox means success.
        if self.editing_ghsa.is_some() {
            let still_queued =
                hub(cx).read(cx).store.outbox(Some(self.account)).unwrap_or_default().iter().any(|e| e.id == id as i64);
            if !still_queued {
                self.asked = None;
                self.finish_success(cx);
                cx.notify();
            }
        }
    }

    fn finish_success(&self, cx: &mut Context<Self>) {
        let (account, repo) = (self.account, self.repo.clone());
        hub(cx).clone().update(cx, |hub, cx| {
            hub.engine.want(account, wants::advisories(&repo), Priority::Now, 0);
            hub.open_as(How::Replace, account, Route::security(repo, SecurityTab::Advisories), cx);
        });
    }

    fn add_product(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.products.push(make_product_row("npm".into(), String::new(), String::new(), String::new(), window, cx));
        cx.notify();
    }

    fn remove_product(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.products.len() {
            self.products.remove(index);
            cx.notify();
        }
    }

    fn cvss_metric_row<T: Copy + PartialEq + 'static>(
        &self,
        (id_prefix, label): (&'static str, &'static str),
        options: &'static [T],
        current: T,
        name_of: fn(T) -> &'static str,
        set: fn(&mut Cvss31, T),
        cx: &mut Context<Self>,
    ) -> Div {
        let buttons = options.iter().enumerate().map(|(i, &opt)| {
            let text = name_of(opt);
            Button::new((id_prefix, i)).xsmall().label(text).selected(opt == current).on_click(cx.listener(
                move |this, _, _, cx| {
                    set(&mut this.cvss, opt);
                    cx.notify();
                },
            ))
        });
        hstack(8.)
            .flex_wrap()
            .child(div().w(px(150.)).flex_none().text_size(px(12.)).child(label))
            .child(hstack(4.).flex_wrap().children(buttons))
    }

    fn severity_section(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let mode_bar = hstack(8.)
            .child(
                Button::new("sev-mode-simple")
                    .small()
                    .label("Simple severity")
                    .selected(self.severity_mode == SeverityMode::Simple)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.severity_mode = SeverityMode::Simple;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("sev-mode-cvss")
                    .small()
                    .label("CVSS 3.1 calculator")
                    .selected(self.severity_mode == SeverityMode::Cvss)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.severity_mode = SeverityMode::Cvss;
                        cx.notify();
                    })),
            );

        let body = match self.severity_mode {
            SeverityMode::Simple => {
                let choices = SEVERITIES.iter().enumerate().map(|(i, &(val, label))| {
                    Button::new(("sev-choice", i))
                        .small()
                        .label(label)
                        .selected(self.severity.eq_ignore_ascii_case(val))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.severity = val.into();
                            cx.notify();
                        }))
                });
                hstack(6.).flex_wrap().children(choices)
            }
            SeverityMode::Cvss => {
                let score = self.cvss.score();
                let sev = self.cvss.severity();
                let vec_str = self.cvss.vector();
                let summary = hstack(10.)
                    .flex_wrap()
                    .p(px(10.))
                    .rounded(px(6.))
                    .bg(color(p.bg_muted))
                    .child(severity_tag(sev, p))
                    .child(strong(format!("{score:.1} / 10")))
                    .child(small_note(vec_str, cx));
                vstack(8.)
                    .child(summary)
                    .child(self.cvss_metric_row(
                        ("cvss-av", "Attack vector (AV)"),
                        &AttackVector::ALL,
                        self.cvss.av,
                        AttackVector::label,
                        |c, v| c.av = v,
                        cx,
                    ))
                    .child(self.cvss_metric_row(
                        ("cvss-ac", "Attack complexity (AC)"),
                        &AttackComplexity::ALL,
                        self.cvss.ac,
                        AttackComplexity::label,
                        |c, v| c.ac = v,
                        cx,
                    ))
                    .child(self.cvss_metric_row(
                        ("cvss-pr", "Privileges required (PR)"),
                        &PrivilegesRequired::ALL,
                        self.cvss.pr,
                        PrivilegesRequired::label,
                        |c, v| c.pr = v,
                        cx,
                    ))
                    .child(self.cvss_metric_row(
                        ("cvss-ui", "User interaction (UI)"),
                        &UserInteraction::ALL,
                        self.cvss.ui,
                        UserInteraction::label,
                        |c, v| c.ui = v,
                        cx,
                    ))
                    .child(self.cvss_metric_row(
                        ("cvss-s", "Scope (S)"),
                        &Scope::ALL,
                        self.cvss.s,
                        Scope::label,
                        |c, v| c.s = v,
                        cx,
                    ))
                    .child(self.cvss_metric_row(
                        ("cvss-c", "Confidentiality (C)"),
                        &Impact::ALL,
                        self.cvss.c,
                        Impact::label,
                        |c, v| c.c = v,
                        cx,
                    ))
                    .child(self.cvss_metric_row(
                        ("cvss-i", "Integrity (I)"),
                        &Impact::ALL,
                        self.cvss.i,
                        Impact::label,
                        |c, v| c.i = v,
                        cx,
                    ))
                    .child(self.cvss_metric_row(
                        ("cvss-a", "Availability (A)"),
                        &Impact::ALL,
                        self.cvss.a,
                        Impact::label,
                        |c, v| c.a = v,
                        cx,
                    ))
            }
        };

        vstack(8.).child(field_label("Severity", false, cx)).child(mode_bar).child(body)
    }

    fn products_section(&self, cx: &mut Context<Self>) -> Div {
        let view = cx.weak_entity();
        let rows = self.products.iter().enumerate().map(|(i, row)| {
            let current = row.ecosystem.clone();
            let menu_view = view.clone();
            let eco = Button::new(("prod-eco", i)).label(current.clone()).dropdown_caret(true).dropdown_menu(
                move |mut menu, _, _| {
                    for &opt in &ECOSYSTEMS {
                        let pick = menu_view.clone();
                        menu = menu.item(PopupMenuItem::new(opt).checked(current == opt).on_click(move |_, _, cx| {
                            let _ = pick.update(cx, |this, cx| {
                                if let Some(p) = this.products.get_mut(i) {
                                    p.ecosystem = opt.into();
                                    cx.notify();
                                }
                            });
                        }));
                    }
                    menu
                },
            );
            let remove = Button::new(("prod-rm", i))
                .icon(Octicon::Trash)
                .label("Remove")
                .on_click(cx.listener(move |this, _, _, cx| this.remove_product(i, cx)));
            hstack(8.)
                .flex_wrap()
                .child(eco)
                .child(div().flex_1().min_w(px(140.)).child(Input::new(&row.package).aria_label("Package name")))
                .child(div().w(px(150.)).child(Input::new(&row.range).aria_label("Affected versions")))
                .child(div().w(px(140.)).child(Input::new(&row.patched).aria_label("Patched versions")))
                .child(remove)
        });
        let add = Button::new("prod-add")
            .small()
            .icon(Octicon::Plus)
            .label("Add affected product")
            .on_click(cx.listener(|this, _, window, cx| this.add_product(window, cx)));
        vstack(8.)
            .child(field_label("Affected products", false, cx))
            .child(boxed(cx).p(px(12.)).gap(px(8.)).children(rows).child(div().flex().child(add)))
    }

    fn page_title(&self) -> &'static str {
        if self.editing_ghsa.is_some() {
            "Edit advisory"
        } else if self.is_admin == Some(true) {
            "New draft advisory"
        } else {
            "Report a vulnerability"
        }
    }

    fn submit_label(&self) -> &'static str {
        if self.editing_ghsa.is_some() {
            "Save"
        } else if self.is_admin == Some(true) {
            "Create draft advisory"
        } else {
            "Submit report"
        }
    }
}

fn make_product_row(
    ecosystem: String,
    pkg: String,
    range: String,
    patched: String,
    window: &mut Window,
    cx: &mut Context<AdvisoryFormPage>,
) -> ProductRow {
    let package = cx.new(|cx| InputState::new(window, cx).placeholder("Package name").default_value(pkg));
    let range = cx.new(|cx| InputState::new(window, cx).placeholder("Affected (e.g. < 1.2.0)").default_value(range));
    let patched = cx.new(|cx| InputState::new(window, cx).placeholder("Patched (e.g. 1.2.0)").default_value(patched));
    ProductRow { ecosystem, package, range, patched }
}

impl Focusable for AdvisoryFormPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for AdvisoryFormPage {
    fn title(&self, _: &App) -> SharedString {
        format!("{} · {}", self.page_title(), self.repo).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Megaphone, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        match &self.editing_ghsa {
            Some(ghsa) => Some(Route::Advisory { repo: self.repo.clone(), ghsa: ghsa.clone() }),
            None => Some(Route::NewAdvisory { repo: self.repo.clone() }),
        }
    }
}

impl Render for AdvisoryFormPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let ready = self.is_ready(cx) && self.asked.is_none();
        let submit = Button::new("advisory-submit")
            .primary()
            .label(if self.asked.is_some() { "Sending..." } else { self.submit_label() })
            .disabled(!ready)
            .on_click(cx.listener(|this, _, _, cx| this.submit(cx)));

        let form = page_column(window).py(px(20.)).pb(px(40.)).child(
            vstack(16.)
                .max_w(px(780.))
                .child(heading(self.page_title()))
                .children(self.error.as_ref().map(|err| trouble(err.clone(), cx)))
                .child(
                    vstack(6.)
                        .child(field_label("Title", true, cx))
                        .child(Input::new(&self.title).aria_label("Advisory title")),
                )
                .child(
                    vstack(6.)
                        .child(field_label("Description", true, cx))
                        .child(Textarea::new(&self.description).aria_label("Advisory description")),
                )
                .child(self.products_section(cx))
                .child(self.severity_section(cx))
                .child(
                    vstack(6.)
                        .child(field_label("CWEs", false, cx))
                        .child(Input::new(&self.cwes).aria_label("CWE identifiers"))
                        .child(small_note("Comma-separated, for example CWE-79, CWE-89.", cx)),
                )
                .child(hstack(8.).child(submit)),
        );

        div()
            .id("advisory-form-page")
            .key_context("RepoForm")
            .track_focus(&self.focus)
            .size_full()
            .overflow_y_scroll()
            .bg(color(p.bg_default))
            .child(form)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn parses_comma_separated_cwes() {
        assert_eq!(parse_cwes("cwe-79, CWE-89 , , cwe-20"), vec!["CWE-79", "CWE-89", "CWE-20"]);
        assert!(parse_cwes("  ").is_empty());
    }
}
