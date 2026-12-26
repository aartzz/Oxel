//! Values set here and defaults inherited from the organization.

use super::{
    direct::{Sends, Sent, send},
    environments::field,
    meta,
};
use crate::{
    bits::{hstack, strong, vstack},
    hub,
    insights::{Part, Tries, card, missing, scrolled, start},
    repos::{small_note, trouble},
};
use github::properties::{Property, PropertyValue, Value};
use gpui_kit::{prelude::*, *};
use std::collections::BTreeMap;
use sync::{
    Want,
    automation::Change,
    code,
    hooks::HookChange,
    properties::{self, PropertyChange},
};
use ui::{
    ActiveLook, Button, ButtonVariants, Checkbox, Disableable, DropdownMenu, Input, InputState, PopupMenuItem, color,
};

fn words(value: &Value) -> String {
    match value {
        Value::One(s) => s.clone(),
        Value::Many(list) => list.join(", "),
        Value::None => "No value".into(),
    }
}

fn read_only(p: &Property) -> Option<&'static str> {
    if !matches!(p.value_type.as_str(), "string" | "url" | "single_select" | "multi_select" | "true_false") {
        Some("Oxel doesn't know this kind.")
    } else if p.values_editable_by.as_deref() != Some("org_and_repo_actors") {
        Some("Only the organization can change this.")
    } else {
        None
    }
}

#[derive(Default)]
struct Draft {
    before: Value,
    after: Value,
    input: Option<Entity<InputState>>,
}

impl Draft {
    fn follow(&mut self, value: &Value) {
        if self.before.same(&self.after) && !self.before.same(value) {
            self.before = value.clone();
            self.after = value.clone();
            self.input = None;
        }
    }

    fn problem(&self, p: &Property) -> Option<&'static str> {
        if read_only(p).is_some() {
            return None;
        }
        if self.after == Value::None && p.required && p.default_value == Value::None {
            return Some("A value is required.");
        }
        if p.value_type == "url"
            && let Value::One(s) = &self.after
            && !s.starts_with("https://")
            && !s.starts_with("http://")
        {
            return Some("Start the address with https:// or http://.");
        }
        None
    }
}

type Rows = BTreeMap<String, (Property, Draft)>;

fn changes(rows: &Rows) -> PropertyChange {
    let changes = rows
        .iter()
        .filter(|(_, (p, d))| read_only(p).is_none() && !d.before.same(&d.after))
        .map(|(name, (_, d))| (name.clone(), d.before.clone(), d.after.clone()))
        .collect();
    PropertyChange { changes }
}

pub(super) struct Properties {
    account: u64,
    repo: String,
    rows: Rows,
    sent: Sent,
    tries: Tries,
}

impl Properties {
    pub fn new(account: u64, repo: String, cx: &mut Context<Self>) -> Self {
        let mut this = Self { account, repo, rows: Rows::new(), sent: Sent::Idle, tries: Tries::default() };
        start(&mut this, cx);
        this
    }

    // A draw or a new answer can precede InputEvent::Change.
    fn typed(&mut self, cx: &App) {
        for (_, d) in self.rows.values_mut() {
            if let Some(input) = &d.input {
                let text = input.read(cx).value().to_string();
                if text.is_empty() && matches!(&d.after, Value::One(s) if s.is_empty()) {
                    continue;
                }
                d.after = if text.is_empty() { Value::None } else { Value::One(text) };
            }
        }
    }

    fn answer(&mut self, schema: &[Property], values: &[PropertyValue], cx: &App) {
        self.typed(cx);
        let mut next = Rows::new();
        for p in schema {
            next.insert(p.property_name.clone(), (p.clone(), Draft::default()));
        }
        for v in values {
            next.entry(v.property_name.clone()).or_insert_with(|| {
                (Property { property_name: v.property_name.clone(), ..Default::default() }, Draft::default())
            });
        }
        for (name, (p, d)) in &mut next {
            if let Some((old, previous)) = self.rows.remove(name)
                && old.value_type == p.value_type
                && read_only(p).is_none()
            {
                *d = previous;
            }
            let value = values.iter().find(|v| v.property_name == *name).map_or(&Value::None, |v| &v.value);
            d.follow(value);
        }
        self.rows = next;
    }

    fn edit(&mut self, name: &str, value: Value, cx: &mut Context<Self>) {
        if let Some((p, d)) = self.rows.get_mut(name)
            && read_only(p).is_none()
            && !self.sent.busy()
        {
            d.after = value;
            self.sent = Sent::Idle;
            cx.notify();
        }
    }

    fn row(p: &Property, d: &mut Draft, busy: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let name = p.property_name.clone();
        let mut row = vstack(6.)
            .pt(px(12.))
            .border_t_1()
            .border_color(color(cx.palette().border_muted))
            .child(strong(name.clone()))
            .children(p.description.clone().map(|s| small_note(s, cx)));
        let mut notes = Vec::new();
        if p.required {
            notes.push("Required".into());
        }
        if p.default_value != Value::None {
            notes.push(format!("Default: {}", words(&p.default_value)));
        }
        if !notes.is_empty() {
            row = row.child(small_note(notes.join(" · "), cx));
        }
        if let Some(why) = read_only(p) {
            return row.child(words(&d.after)).child(small_note(why, cx));
        }
        match p.value_type.as_str() {
            "string" | "url" => {
                let text = match &d.after {
                    Value::One(s) => s.clone(),
                    _ => String::new(),
                };
                let input = d.input.get_or_insert_with(|| field("No value", text, window, cx));
                row = row.child(Input::new(input).aria_label(name).disabled(busy));
            }
            "multi_select" => {
                for option in &p.allowed_values {
                    let checked = matches!(&d.after, Value::Many(list) if list.contains(option));
                    let (name, option) = (name.clone(), option.clone());
                    let id = SharedString::from(format!("property-{name}-{option}"));
                    let check = Checkbox::new(id).label(option.clone()).checked(checked).disabled(busy);
                    row = row.child(check.on_change(cx.listener(move |this, on: &bool, _, cx| {
                        let Some((_, d)) = this.rows.get(&name) else { return };
                        let mut list = match &d.after {
                            Value::Many(list) => list.clone(),
                            _ => vec![],
                        };
                        list.retain(|s| s != &option);
                        if *on {
                            list.push(option.clone());
                        }
                        let value = if list.is_empty() { Value::None } else { Value::Many(list) };
                        this.edit(&name, value, cx);
                    })));
                }
            }
            _ => {
                let boolean = p.value_type == "true_false";
                let options = if boolean { vec!["true".into(), "false".into()] } else { p.allowed_values.clone() };
                let mut choices: Vec<_> = options.into_iter().map(Value::One).collect();
                if boolean || !p.required {
                    choices.push(Value::None);
                }
                let label = move |v: &Value| match v {
                    Value::One(s) if boolean && s == "true" => "True".into(),
                    Value::One(s) if boolean && s == "false" => "False".into(),
                    _ => words(v),
                };
                let now = if !choices.contains(&d.after) && d.after == Value::None {
                    p.default_value.clone()
                } else {
                    d.after.clone()
                };
                let button = Button::new(SharedString::from(format!("property-{name}")))
                    .label(label(&now))
                    .accessibility_label(name.clone())
                    .dropdown_caret(true)
                    .disabled(busy);
                let view = cx.weak_entity();
                row = row.child(hstack(0.).child(button.dropdown_menu(move |mut menu, _, _| {
                    for value in &choices {
                        let (view, name, value) = (view.clone(), name.clone(), value.clone());
                        let item = PopupMenuItem::new(label(&value)).checked(value == now);
                        menu = menu.item(item.on_click(move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| this.edit(&name, value.clone(), cx));
                        }));
                    }
                    menu
                })));
            }
        }
        row.children(d.problem(p).map(|why| trouble(why, cx)))
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        self.typed(cx);
        let delta = changes(&self.rows);
        if delta.changes.is_empty() || self.rows.values().any(|(p, d)| d.problem(p).is_some()) {
            return;
        }
        let change = Change::Hook { repo: self.repo.clone(), change: HookChange::Properties(delta) };
        send(
            self,
            self.account,
            change,
            "Saved",
            |this, _, _| {
                for (_, d) in this.rows.values_mut() {
                    d.before.clone_from(&d.after);
                }
            },
            cx,
        );
    }

    fn body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(info) = meta(self.account, &self.repo, cx) else {
            return missing(self, &code::repository(&self.repo), "GitHub hasn't sent the repository.", cx);
        };
        let card = card("Custom properties", "What the organization wants to know about its repositories.", cx);
        if info.owner.kind != "Organization" {
            return card
                .child(small_note("Only repositories of an organization have custom properties.", cx))
                .into_any_element();
        }
        let want = properties::values(&self.repo);
        let hub = hub(cx).read(cx);
        if hub.saved::<Vec<PropertyValue>>(self.account, &want).is_none() {
            return missing(self, &want, "GitHub hasn't sent the values.", cx);
        }
        if self.rows.is_empty() {
            let schema = properties::schema(&info.owner.login);
            if hub.saved::<Vec<Property>>(self.account, &schema).is_none() {
                return missing(self, &schema, "The organization hasn't shared its properties.", cx);
            }
            return card.child(small_note("The organization hasn't defined any.", cx)).into_any_element();
        }
        self.typed(cx);
        let busy = self.sent.busy();
        let rows = self.rows.values_mut().map(|(p, d)| Self::row(p, d, busy, window, cx));
        let card = card.children(rows);
        let clean = changes(&self.rows).changes.is_empty();
        let wrong = self.rows.values().any(|(p, d)| d.problem(p).is_some());
        let save = Button::new("properties-save")
            .primary()
            .label("Save changes")
            .loading(busy)
            .disabled(clean || wrong || busy)
            .on_click(cx.listener(|this, _, _, cx| this.save(cx)));
        let cancel =
            Button::new("properties-cancel").label("Cancel").disabled(busy).on_click(cx.listener(|this, _, _, cx| {
                this.rows.clear();
                this.sent = Sent::Idle;
                this.reload(cx);
            }));
        let said = self.sent.shown(cx).filter(|_| clean || !matches!(self.sent, Sent::Done(_)));
        card.child(hstack(8.).flex_wrap().child(save).child(cancel).children(said)).into_any_element()
    }
}

impl Sends for Properties {
    fn sent(&mut self) -> &mut Sent {
        &mut self.sent
    }
}

impl Part for Properties {
    fn account(&self) -> u64 {
        self.account
    }

    fn fresh(&self) -> u64 {
        super::FRESH
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }

    fn wants(&self, cx: &App) -> Vec<Want> {
        let mut wants = vec![code::repository(&self.repo)];
        if let Some(info) = meta(self.account, &self.repo, cx)
            && info.owner.kind == "Organization"
        {
            wants.extend([properties::values(&self.repo), properties::schema(&info.owner.login)]);
        }
        wants
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.sent.busy() {
            return;
        }
        let Some(info) = meta(self.account, &self.repo, cx) else { return };
        if info.owner.kind != "Organization" {
            return;
        }
        let hub = hub(cx).read(cx);
        let Some(values) = hub.saved::<Vec<PropertyValue>>(self.account, &properties::values(&self.repo)) else {
            return;
        };
        let schema = hub.saved::<Vec<Property>>(self.account, &properties::schema(&info.owner.login));
        self.answer(schema.as_deref().map_or(&[], Vec::as_slice), &values, cx);
    }
}

impl Render for Properties {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        scrolled("custom-properties", self.body(window, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn team() -> Property {
        Property {
            property_name: "team".into(),
            value_type: "string".into(),
            values_editable_by: Some("org_and_repo_actors".into()),
            ..Default::default()
        }
    }

    #[test]
    fn only_edits_go_back() {
        let old = Value::One("core".into());
        let clear = Draft { before: old.clone(), ..Default::default() };
        let reordered = Draft {
            before: Value::Many(vec!["a".into(), "b".into()]),
            after: Value::Many(vec!["b".into(), "a".into()]),
            ..Default::default()
        };
        let locked = Draft { after: old.clone(), ..Default::default() };
        let rows = Rows::from([
            ("team".into(), (team(), clear)),
            ("platforms".into(), (Property { value_type: "multi_select".into(), ..team() }, reordered)),
            ("unknown".into(), (Property { value_type: "future".into(), ..team() }, locked)),
        ]);
        assert_eq!(changes(&rows).changes, vec![("team".into(), old, Value::None)]);
    }

    #[test]
    fn new_values_leave_edits_alone() {
        let mut d = Draft::default();
        let old = Value::One("https://example.com".into());
        d.follow(&old);
        let url = Property { value_type: "url".into(), ..team() };
        assert!(d.problem(&url).is_none());
        d.after = Value::One("example.org".into());
        d.follow(&Value::None);
        assert_eq!(d.before, old);
        assert_eq!(d.after, Value::One("example.org".into()));
        assert!(d.problem(&url).is_some());
    }

    #[gpui_kit::test]
    fn typing_as_an_answer_arrives(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let store = std::sync::Arc::new(store::Store::open(&dir.path().join("oxel.db")).unwrap());
        let ana = github::models::User { id: 1, login: "ana".into(), ..Default::default() };
        store.save_account(&ana).unwrap();
        let repo = "acme/rocket";
        let save = |want: Want, body: &str| store.save_page(1, &want.key(), body, None, None).unwrap();
        save(code::repository(repo), r#"{"owner":{"login":"acme","type":"Organization"}}"#);
        save(
            properties::schema("acme"),
            r#"[{"property_name":"team","value_type":"string",
            "values_editable_by":"org_and_repo_actors"}]"#,
        );
        save(properties::values(repo), r#"[{"property_name":"team","value":"core"}]"#);
        crate::code::testing::start(store, dir.path(), cx);
        let mut page = None;
        let window = cx.add_window(|window, cx| {
            let made = cx.new(|cx| Properties::new(1, repo.into(), cx));
            page = Some(made.clone());
            gpui_kit::component::Root::new(made, window, cx)
        });
        let page = page.unwrap();
        cx.run_until_parked();
        let input = cx.read(|cx| page.read(cx).rows["team"].1.input.clone().unwrap());
        window.update(cx, |_, window, cx| input.update(cx, |field, cx| field.focus(window, cx))).unwrap();
        cx.simulate_keystrokes(window.into(), "secondary-a");
        AnyWindowHandle::from(window)
            .update(cx, |_, window, cx| {
                input.update(cx, |field, cx| field.replace_text_in_range(None, "tools", window, cx));
                page.update(cx, |this, cx| {
                    let value = PropertyValue { property_name: "team".into(), value: Value::One("other".into()) };
                    this.answer(&[team()], &[value], cx);
                });
                window.draw(cx).clear(cx);
            })
            .unwrap();
        cx.run_until_parked();
        cx.read(|cx| {
            let draft = &page.read(cx).rows["team"].1;
            assert_eq!(draft.input.as_ref().unwrap().read(cx).value().to_string(), "tools");
            assert_eq!(draft.before, Value::One("core".into()));
            assert_eq!(draft.after, Value::One("tools".into()));
        });
    }
}
