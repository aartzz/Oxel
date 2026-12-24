//! Branch protection as it was before rulesets. Each switch is sent by itself.

use gpui_kit::{prelude::*, *};
use serde_json::{Value, json};
use sync::{
    Want, code,
    repo_settings::SettingChange,
    rulesets::{self as rs, Kind},
};
use ui::{Button, ButtonVariants, Disableable, Switch};

use super::{
    form::{Form, Status, refusal, row},
    rules::confirm,
    ruleset::hand_over,
};
use crate::{
    Route,
    bits::{hstack, vstack},
    hub,
    insights::{Part, Tries, card, missing, scrolled, start},
    repos::small_note,
};

pub(super) struct Older {
    account: u64,
    repo: String,
    form: Entity<Form>,
    tries: Tries,
}

impl Older {
    pub fn new(account: u64, repo: String, cx: &mut Context<Self>) -> Self {
        let form = cx.new(|cx| Form::new(account, repo.clone(), cx));
        cx.observe(&form, |_, _, cx| cx.notify()).detach();
        let mut this = Self { account, repo, form, tries: Tries::default() };
        start(&mut this, cx);
        this
    }

    fn rule(&self, rule: &Value, cx: &Context<Self>) -> Div {
        let (id, pattern) = (rule["id"].as_str().unwrap_or_default(), rule["pattern"].as_str().unwrap_or_default());
        let on = |key: &str| rule[key].as_bool() == Some(true);
        let mut all = card(pattern.to_string(), caught(rule), cx);
        for field in rs::PROTECTION {
            let now = rule[field.id].clone();
            // What belongs to another switch shows only while that one is on.
            let above = match field.id {
                "requiredApprovingReviewCount"
                | "dismissesStaleReviews"
                | "requiresCodeOwnerReviews"
                | "requireLastPushApproval" => Some("requiresApprovingReviews"),
                "requiredStatusCheckContexts" | "requiresStrictStatusChecks" => Some("requiresStatusChecks"),
                "requiredDeploymentEnvironments" => Some("requiresDeployments"),
                "lockAllowsFetchAndMerge" => Some("lockBranch"),
                "blocksCreations" => Some("restrictsPushes"),
                _ => None,
            };
            if now.is_null() || above.is_some_and(|above| !on(above)) {
                continue;
            }
            let change = {
                let id = id.to_string();
                move |to: Value| SettingChange::Protection { id: id.clone(), field: Some((field.id.into(), to)) }
            };
            let send = {
                let (form, now, pattern) = (self.form.clone(), now.clone(), pattern.to_string());
                let change = change.clone();
                move |to: Value, window: &mut Window, cx: &mut App| {
                    let loosens = rs::protection_loosens(field, &now, &to);
                    let line = match &to {
                        Value::Bool(on) => format!("{}: {}", field.name, if *on { "on" } else { "off" }),
                        to => format!("{}: {to}, before {now}", field.name),
                    };
                    let (form, change) = (form.clone(), change(to));
                    if !loosens {
                        return form.update(cx, |form, cx| form.send(change, cx));
                    }
                    let go =
                        move |_: &mut Window, cx: &mut App| form.update(cx, |form, cx| form.send(change.clone(), cx));
                    confirm(format!("Allow more on {pattern}?"), vec![line], "Change it", go, window, cx);
                }
            };
            let key = format!("{id}:{}", field.id);
            let (value, inner) = (now.clone(), above.is_some());
            let control = move |locked: bool| match field.kind {
                Kind::Switch => Switch::new(SharedString::from(key))
                    .accessibility_label(field.name)
                    .checked(value == json!(true))
                    .disabled(locked)
                    .on_click(move |on: &bool, window, cx| send(json!(on), window, cx))
                    .into_any_element(),
                Kind::Number(least, most) => {
                    let n = value.as_u64().unwrap_or(least);
                    let (less, more) = (send.clone(), send);
                    let button = |sign: &'static str, words: String| {
                        Button::new(SharedString::from(format!("{key}{sign}")))
                            .small()
                            .label(sign)
                            .accessibility_label(words)
                    };
                    let minus = button("−", format!("Fewer {}", field.name)).disabled(locked || n <= least);
                    let plus = button("+", format!("More {}", field.name)).disabled(locked || n >= most);
                    let minus = minus.on_click(move |_, window, cx| less(json!(n.saturating_sub(1)), window, cx));
                    let plus = plus.on_click(move |_, window, cx| more(json!(n + 1), window, cx));
                    hstack(8.).child(minus).child(n.to_string()).child(plus).into_any_element()
                }
                _ => {
                    let names = field.names(&value);
                    let words = if names.is_empty() { "None".into() } else { names.join(", ") };
                    div().max_w(px(260.)).child(words).into_any_element()
                }
            };
            all = all.child(
                row(&self.form, field.name, "", &change(json!(true)), control, cx).when(inner, |d| d.pl(px(24.))),
            );
        }
        all.child(self.ways_on(rule, id, pattern, cx))
    }

    fn ways_on(&self, rule: &Value, id: &str, pattern: &str, cx: &Context<Self>) -> Div {
        let (set, left) = rs::as_ruleset(rule);
        let route = Route::Ruleset { repo: self.repo.clone(), id: None };
        let account = self.account;
        let copy = Button::new(SharedString::from(format!("copy:{id}"))).label("Copy to a ruleset");
        let copy = copy.on_click(move |_, _, cx| {
            hand_over(set.clone(), cx);
            let route = route.clone();
            hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, false, cx));
        });
        let (form, name) = (self.form.clone(), pattern.to_string());
        let drop = SettingChange::Protection { id: id.into(), field: None };
        let status = self.form.read(cx).status(&drop);
        let refused = if let Status::Refused(old) = &status { Some(refusal(&self.form, old, cx)) } else { None };
        let on = rs::PROTECTION.iter().filter(|f| f.more == rs::More::Stricter && rule[f.id] == true);
        let mut lines: Vec<String> = on.map(|f| format!("{}: holds no longer", f.name)).collect();
        for (key, words) in
            [("allowsForcePushes", "Force pushes are allowed"), ("allowsDeletions", "It can be deleted")]
        {
            if rule[key] == false {
                lines.push(words.into());
            }
        }
        let delete = Button::new(SharedString::from(format!("delete:{id}"))).danger().label("Delete");
        let delete = delete.on_click(move |_, window, cx| {
            let (form, drop) = (form.clone(), drop.clone());
            let go = move |_: &mut Window, cx: &mut App| form.update(cx, |form, cx| form.send(drop.clone(), cx));
            confirm(format!("Delete the rule for {name}?"), lines.clone(), "Delete", go, window, cx);
        });
        let left = left.into_iter().map(|words| small_note(words, cx));
        let about = "The copy is off at first, and you see it before it's made. This rule stays.";
        vstack(8.)
            .pt(px(8.))
            .child(small_note(about, cx))
            .children(left)
            .children(refused)
            .child(hstack(8.).child(copy).child(delete))
    }
}

fn caught(rule: &Value) -> String {
    let refs = &rule["matchingRefs"];
    let names: Vec<_> = refs["nodes"].as_array().into_iter().flatten().filter_map(|n| n["name"].as_str()).collect();
    match refs["totalCount"].as_u64().unwrap_or(0) {
        0 => "No branch of now is caught.".into(),
        n if n as usize > names.len() => format!("Catches {n} branches, such as {}", names.join(", ")),
        _ => format!("Catches {}", names.join(", ")),
    }
}

impl Part for Older {
    fn account(&self) -> u64 {
        self.account
    }

    fn fresh(&self) -> u64 {
        super::FRESH
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        vec![code::repository(&self.repo), rs::protections(&self.repo)]
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Older {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let want = rs::protections(&self.repo);
        let Some(answer) = hub(cx).read(cx).saved::<Value>(self.account, &want) else {
            return missing(self, &want, "This repository has no branch protection.", cx);
        };
        let rules = answer["repository"]["branchProtectionRules"]["nodes"].as_array().cloned().unwrap_or_default();
        let words = "Rulesets replace these rules. Both hold at the same time, and the stricter one counts.";
        let all = vstack(24.).child(small_note(words, cx));
        let none = rules.is_empty().then(|| small_note("There are no rules of this kind.", cx));
        scrolled("older-rules", all.children(none).children(rules.iter().map(|rule| self.rule(rule, cx))))
    }
}
