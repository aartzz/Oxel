//! Usage settings section: metered billing usage by product and Copilot premium requests by model.
//!
//! Read-only. Asks GitHub at most every 10 minutes for the running month and once a day for past
//! months. Missing amounts or quantities are shown as `—`, never as 0 or free.

use std::collections::HashSet;

use github::{scopes, usage::UsageAnswer};
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{
    PageState, Priority, Want,
    usage::{self, SCOPE, UsageReport, UsageRow, YearMonth, format_money, format_quantity, is_unavailable, summarize},
};
use ui::{ActiveLook, Button, ButtonVariants, Disableable, Octicon, Spinner, color, octicon, time};

use super::rows::{card, group, page};
use crate::{
    Gap,
    bits::{hstack, strong, vstack},
    hub, outside, refused,
    sign_in::SignInAgain,
};

const BILLING_URL: &str = "https://github.com/settings/billing";

pub struct Usage {
    account: u64,
    login: String,
    current: YearMonth,
    selected: YearMonth,
    keys_watched: HashSet<String>,

    summary: Option<UsageAnswer>,
    premium: Option<UsageAnswer>,
    summary_state: PageState,
    premium_state: PageState,
    report: UsageReport,
}

impl Usage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let (year, month) = time::month_of(time::now());
        Self::at_month(YearMonth::new(year, month), cx)
    }

    pub(crate) fn at_month(current: YearMonth, cx: &mut Context<Self>) -> Self {
        let (account, login) = hub(cx).read(cx).main_account().map_or((0, String::new()), |a| (a.id, a.login.clone()));

        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| match change {
            Change::Accounts => {
                let accounts = &hub(cx).read(cx).accounts;
                if let Some(found) = accounts.iter().find(|a| a.id == this.account) {
                    if found.login != this.login {
                        this.login = found.login.clone();
                        this.ask(false, cx);
                    }
                } else {
                    let (id, login) = accounts.first().map_or((0, String::new()), |a| (a.id, a.login.clone()));
                    this.account = id;
                    this.login = login;
                    this.ask(false, cx);
                }
                this.reload(cx);
            }
            Change::Page(acc, key) if *acc == this.account && this.keys_watched.contains(key) => {
                this.reload(cx);
            }
            _ => {}
        })
        .detach();

        let mut this = Self {
            account,
            login,
            current,
            selected: current,
            keys_watched: HashSet::new(),
            summary: None,
            premium: None,
            summary_state: PageState::default(),
            premium_state: PageState::default(),
            report: UsageReport::default(),
        };
        this.reload(cx);
        this.ask(false, cx);
        this
    }

    fn has_scope(&self, cx: &App) -> bool {
        self.account != 0 && hub(cx).read(cx).engine.has_scope(self.account, SCOPE) == Some(true)
    }

    fn summary_want(&self) -> Want {
        usage::summary(&self.login, self.selected.year, self.selected.month)
    }

    fn premium_want(&self) -> Want {
        usage::premium_requests(&self.login, self.selected.year, self.selected.month)
    }

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        if self.account == 0 || self.login.is_empty() {
            return;
        }
        self.keys_watched.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    fn ask(&mut self, force: bool, cx: &App) {
        if self.account == 0 || self.login.is_empty() || !self.has_scope(cx) {
            return;
        }
        let max_age = if force { 0 } else { self.selected.max_age(self.current) };
        let summary = self.summary_want();
        let premium = self.premium_want();
        self.want(summary, max_age, cx);
        self.want(premium, max_age, cx);
    }

    fn switch_account(&mut self, id: u64, login: String, cx: &mut Context<Self>) {
        if self.account == id {
            return;
        }
        self.account = id;
        self.login = login;
        self.reload(cx);
        self.ask(false, cx);
    }

    pub(crate) fn select_month(&mut self, month: YearMonth, cx: &mut Context<Self>) {
        if month == self.selected || month > self.current {
            return;
        }
        self.selected = month;
        self.reload(cx);
        self.ask(false, cx);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        if self.account == 0 || self.login.is_empty() {
            self.summary = None;
            self.premium = None;
            self.summary_state = PageState::default();
            self.premium_state = PageState::default();
            self.report = UsageReport::default();
            cx.notify();
            return;
        }
        let h = hub(cx).read(cx);
        let sw = self.summary_want();
        let pw = self.premium_want();
        self.summary_state = h.engine.page_state(self.account, &sw.key());
        self.premium_state = h.engine.page_state(self.account, &pw.key());
        self.summary = h.store.page_as(self.account, &sw.key()).ok().flatten();
        self.premium = h.store.page_as(self.account, &pw.key()).ok().flatten();
        self.report = summarize(self.summary.as_ref(), self.premium.as_ref());
        cx.notify();
    }

    fn account_chooser(&self, cx: &mut Context<Self>) -> Option<Div> {
        let accounts = hub(cx).read(cx).accounts.clone();
        if accounts.len() <= 1 {
            return None;
        }
        let p = cx.palette();
        let pills = card(2., p.bg_muted, p.border_default, hstack(2.)).children(accounts.iter().map(|acc| {
            let active = acc.id == self.account;
            let (id, login) = (acc.id, acc.login.clone());
            let label = login.clone();
            div()
                .id(("usage-account-pick", id))
                .role(Role::Button)
                .aria_label(format!("Account {label}"))
                .aria_selected(active)
                .px(px(10.))
                .py(px(4.))
                .rounded(px(4.))
                .cursor_pointer()
                .map(|d| match active {
                    true => d.bg(color(p.bg_default)).text_color(color(p.fg_default)).font_weight(FontWeight::SEMIBOLD),
                    false => d
                        .text_color(color(p.fg_muted))
                        .hover(|s| s.text_color(color(p.fg_default)).bg(color(p.control_transparent_bg_hover))),
                })
                .on_click(cx.listener(move |this, _, _, cx| this.switch_account(id, login.clone(), cx)))
                .child(format!("@{label}"))
        }));
        Some(hstack(12.).items_center().child(div().text_color(color(p.fg_muted)).child("Account")).child(pills))
    }

    fn month_bar(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let can_back = self.selected.can_go_back(self.current);
        let can_forward = self.selected.can_go_forward(self.current);
        let prev = self.selected.prev();
        let next = self.selected.next();
        let month_label = time::month_name(self.selected.year, self.selected.month);

        let back_btn = Button::new("usage-prev-month")
            .small()
            .icon(Octicon::ChevronLeft)
            .accessibility_label("Previous month")
            .disabled(!can_back)
            .on_click(cx.listener(move |this, _, _, cx| this.select_month(prev, cx)));
        let next_btn = Button::new("usage-next-month")
            .small()
            .icon(Octicon::ChevronRight)
            .accessibility_label("Next month")
            .disabled(!can_forward)
            .on_click(cx.listener(move |this, _, _, cx| this.select_month(next, cx)));
        let billing = outside("usage-billing", "Budgets and payment", Gap::Billing, BILLING_URL).small();

        hstack(12.)
            .justify_between()
            .child(
                hstack(8.)
                    .child(back_btn)
                    .child(
                        div()
                            .min_w(px(140.))
                            .text_center()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(p.fg_default))
                            .child(month_label),
                    )
                    .child(next_btn),
            )
            .child(billing)
    }

    fn permission_card(&self, cx: &App) -> Div {
        let p = cx.palette();
        let account = self.account;
        let sentence = format!("Sign in again so Oxel can {}.", scopes::meanings(&[SCOPE]));
        let btn = Button::new("usage-scope").primary().small().label("Sign in again").on_click(move |_, window, cx| {
            window.dispatch_action(
                Box::new(SignInAgain { account: Some(account), add: vec![SCOPE.into()], ..Default::default() }),
                cx,
            );
        });
        card(12., p.bg_muted, p.border_default, hstack(12.))
            .items_center()
            .justify_between()
            .child(
                hstack(8.)
                    .flex_1()
                    .min_w_0()
                    .child(octicon(Octicon::Lock, p.fg_muted).flex_none())
                    .child(div().flex_1().min_w_0().text_color(color(p.fg_default)).child(sentence)),
            )
            .child(btn)
    }

    fn unavailable_card(&self, cx: &App) -> Div {
        let p = cx.palette();
        let link = outside("usage-unavailable-billing", "Open billing on GitHub", Gap::Billing, BILLING_URL).small();
        card(14., p.bg_muted, p.border_default, hstack(12.))
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(color(p.fg_muted))
                    .child("GitHub doesn't show the usage of this account here."),
            )
            .child(link)
    }

    fn partial_error_banner(
        &self,
        id: &'static str,
        label: &'static str,
        state: &PageState,
        want: Want,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = cx.palette();
        if is_unavailable(state) {
            return card(
                10.,
                p.bg_muted,
                p.border_default,
                div()
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .child(format!("{label}: GitHub doesn't show this for your account here.")),
            );
        }
        let why = state.error.as_deref().map(refused::why).unwrap_or_else(|| "Could not load".into());
        let retry = Button::new(id)
            .small()
            .label("Try again")
            .on_click(cx.listener(move |this, _, _, cx| this.want(want.clone(), 0, cx)));
        card(10., p.bg_danger_muted, p.border_danger_muted, hstack(12.))
            .justify_between()
            .child(div().flex_1().min_w_0().text_color(color(p.fg_danger)).child(format!("{label}: {why}.")))
            .child(retry)
    }

    fn usage_row(&self, row: &UsageRow, cx: &App) -> Div {
        let p = cx.palette();
        let qty = format_quantity(row.gross_quantity, row.unit_type.as_deref());
        let cost = format_money(row.net_amount);

        let included_text = match (row.discount_quantity, row.discount_amount) {
            (Some(dq), _) => format!("Included: {}", format_quantity(Some(dq), row.unit_type.as_deref())),
            (None, Some(da)) => format!("Included: {}", format_money(Some(da))),
            (None, None) => String::new(),
        };

        let bar = row.included_share.map(|share| {
            div()
                .w_full()
                .h(px(4.))
                .rounded(px(2.))
                .bg(color(p.bg_muted))
                .overflow_hidden()
                .child(div().h_full().w(relative(share)).bg(color(p.fg_accent)))
        });

        vstack(6.)
            .px(px(12.))
            .py(px(10.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(
                hstack(12.)
                    .justify_between()
                    .child(strong(row.label.clone()).flex_1().min_w_0().truncate())
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(color(p.fg_default)).child(cost)),
            )
            .child(
                hstack(12.)
                    .justify_between()
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .child(qty)
                    .when(!included_text.is_empty(), |d| d.child(included_text)),
            )
            .children(bar)
    }

    fn rows_box(&self, rows: &[UsageRow], cx: &App) -> Div {
        let p = cx.palette();
        div()
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .overflow_hidden()
            .child(vstack(0.).mb(px(-1.)).children(rows.iter().map(|r| self.usage_row(r, cx))))
    }

    fn body(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        if !self.has_scope(cx) || self.summary_state.needs_scope || self.premium_state.needs_scope {
            return self.permission_card(cx);
        }

        let has_summary = self.summary.is_some();
        let has_premium = self.premium.is_some();
        let any_data = has_summary || has_premium;
        let both_loading = self.summary_state.loading || self.premium_state.loading;

        if !any_data {
            let sum_unavail = is_unavailable(&self.summary_state);
            let prem_unavail = is_unavailable(&self.premium_state);
            if (sum_unavail && prem_unavail)
                || (sum_unavail && self.premium_state.error.is_none() && !self.premium_state.loading)
                || (prem_unavail && self.summary_state.error.is_none() && !self.summary_state.loading)
            {
                return self.unavailable_card(cx);
            }
            if let Some(err) = self.summary_state.error.as_deref().or(self.premium_state.error.as_deref())
                && !both_loading
            {
                let retry = Button::new("usage-retry-all")
                    .small()
                    .label("Try again")
                    .on_click(cx.listener(|this, _, _, cx| this.ask(true, cx)));
                return card(12., p.bg_danger_muted, p.border_danger_muted, hstack(12.))
                    .justify_between()
                    .child(div().flex_1().min_w_0().text_color(color(p.fg_danger)).child(refused::why(err)))
                    .child(retry);
            }
            return hstack(8.)
                .py(px(12.))
                .child(Spinner::new())
                .child(div().text_color(color(p.fg_muted)).child("Loading usage…"));
        }

        let mut parts = vstack(16.);

        // If one of the two endpoints failed while the other succeeded, show a notice for the failed one.
        if !has_summary && self.summary_state.error.is_some() {
            parts = parts.child(self.partial_error_banner(
                "usage-retry-summary",
                "Usage summary",
                &self.summary_state,
                self.summary_want(),
                cx,
            ));
        }
        if !has_premium && self.premium_state.error.is_some() {
            parts = parts.child(self.partial_error_banner(
                "usage-retry-premium",
                "Copilot premium requests",
                &self.premium_state,
                self.premium_want(),
                cx,
            ));
        }

        if self.report.is_empty() {
            if both_loading {
                return parts.child(
                    hstack(8.)
                        .py(px(8.))
                        .child(Spinner::new())
                        .child(div().text_color(color(p.fg_muted)).child("Loading usage…")),
                );
            }
            return parts.child(card(
                16.,
                p.bg_muted,
                p.border_default,
                div().text_color(color(p.fg_muted)).child("No recorded usage for this month."),
            ));
        }

        if !self.report.products.is_empty() {
            parts = parts.child(self.rows_box(&self.report.products, cx));
        }

        if !self.report.copilot_models.is_empty() {
            parts = parts.child(
                vstack(8.)
                    .child(strong("Copilot premium requests"))
                    .child(self.rows_box(&self.report.copilot_models, cx)),
            );
        }

        let label = match self.report.total_lacks_premium {
            true => "Month total without Copilot premium requests",
            false => "Month total",
        };
        let total_row =
            card(12., p.bg_muted, p.border_default, hstack(12.)).justify_between().child(strong(label)).child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(p.fg_default))
                    .child(format_money(self.report.total_net_amount)),
            );
        parts.child(total_row)
    }
}

impl Render for Usage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.account == 0 {
            let p = cx.palette();
            let empty = card(
                16.,
                p.bg_muted,
                p.border_default,
                div().text_color(color(p.fg_muted)).child("Sign in to see your GitHub usage."),
            );
            return page("usage-settings", [empty], cx);
        }

        let mut groups = Vec::new();
        if let Some(chooser) = self.account_chooser(cx) {
            groups.push(chooser);
        }
        groups.push(group("Usage", cx).child(self.month_bar(cx)).child(self.body(cx)));
        page("usage-settings", groups, cx)
    }
}

#[cfg(test)]
mod checks;
