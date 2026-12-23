//! The settings of a space, for a new one and for changing one.

use gpui_kit::{prelude::*, *};
use sync::spaces::{INSTRUCTIONS, Owner, Settings};
use ui::{
    Button, ButtonVariants, Disableable, DropdownMenu, Input, InputEvent, InputState, PopupMenuItem, Radio, Textarea,
    TextareaState,
};

use crate::{
    bits::{hstack, strong, vstack},
    repos::{field_label, small_note, trouble},
};

pub enum SpaceFormEvent {
    /// Something was typed or chosen.
    Changed,
    Save,
    Cancel,
}

pub struct SpaceForm {
    new: bool,
    /// Who the space may belong to. That can't change later.
    pub owners: Vec<Owner>,
    pub owner: Owner,
    name: Entity<InputState>,
    about: Entity<InputState>,
    instructions: Entity<TextareaState>,
    role: String,
    /// It's on its way to GitHub.
    pub busy: bool,
}

impl EventEmitter<SpaceFormEvent> for SpaceForm {}

/// What people have who weren't invited, with the words for it.
pub fn roles(org: bool) -> &'static [(&'static str, &'static str, &'static str)] {
    if org {
        &[
            ("no_access", "Nobody else", "Only people who were invited on GitHub see it."),
            ("reader", "Members can read", "Everyone in the organization sees it."),
            ("writer", "Members can edit", "Everyone in the organization can change it."),
            ("admin", "Members are admins", "Everyone in the organization can change and delete it."),
        ]
    } else {
        &[
            ("no_access", "Private", "Only you and people you invite on GitHub see it."),
            ("reader", "Public", "Everyone on GitHub can read it."),
        ]
    }
}

impl SpaceForm {
    pub fn new(new: bool, owner: Owner, from: &Settings, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = |text: &Option<String>| text.clone().unwrap_or_default();
        let (name, about, how) = (text(&from.name), text(&from.description), text(&from.instructions));
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Launch readiness").default_value(name));
        let about = cx.new(|cx| InputState::new(window, cx).placeholder("What it is for").default_value(about));
        let instructions = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(5, 20)
                .placeholder("What Copilot should know for every question.")
                .default_value(how)
        });
        for field in [&name, &about] {
            cx.subscribe(field, |_, _, event: &InputEvent, cx| Self::typed(event, cx)).detach();
        }
        cx.subscribe(&instructions, |_, _, event: &InputEvent, cx| Self::typed(event, cx)).detach();
        let role = Some(text(&from.role)).filter(|role| !role.is_empty()).unwrap_or("no_access".into());
        Self { new, owners: vec![], owner, name, about, instructions, role, busy: false }
    }

    fn typed(event: &InputEvent, cx: &mut Context<Self>) {
        if matches!(event, InputEvent::Change) {
            Self::changed(cx);
        }
    }

    fn changed(cx: &mut Context<Self>) {
        cx.emit(SpaceFormEvent::Changed);
        cx.notify();
    }

    /// Everything in the form as it is.
    pub fn draft(&self, cx: &App) -> Settings {
        Settings {
            name: Some(self.name.read(cx).value().trim().to_string()),
            description: Some(self.about.read(cx).value().trim().to_string()),
            instructions: Some(self.instructions.read(cx).value().trim().to_string()),
            role: Some(self.role.clone()),
        }
    }

    fn too_long(&self, cx: &App) -> usize {
        self.instructions.read(cx).value().trim().chars().count().saturating_sub(INSTRUCTIONS)
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        if self.is_ready(cx) {
            cx.emit(SpaceFormEvent::Save);
        }
    }

    fn is_ready(&self, cx: &App) -> bool {
        let named = !self.name.read(cx).value().trim().is_empty();
        named && !self.busy && !self.owner.login.is_empty() && self.too_long(cx) == 0
    }

    // Drawing

    fn owner(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (view, owners, now) = (cx.weak_entity(), self.owners.clone(), self.owner.clone());
        let button = Button::new("space-owner")
            .label(now.login.clone())
            .accessibility_label(format!("Owner: {}", now.login))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for owner in owners.clone() {
                    let (view, on) = (view.clone(), owner == now);
                    let item = PopupMenuItem::new(owner.login.clone()).checked(on);
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.owner = owner.clone();
                            // People can't give away as much as organizations.
                            if roles(owner.org).iter().all(|(id, ..)| *id != this.role) {
                                this.role = "no_access".into();
                            }
                            Self::changed(cx);
                        });
                    }));
                }
                menu
            });
        vstack(6.).items_start().child(field_label("Owner", true, cx)).child(button)
    }

    fn role(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let rows = roles(self.owner.org).iter().map(|(id, name, about)| {
            let radio = Radio::new(*id).accessibility_label(*name).checked(self.role == *id);
            hstack(12.)
                .child(radio.on_change(cx.listener(move |this, _, _, cx| {
                    this.role = (*id).into();
                    Self::changed(cx);
                })))
                .child(vstack(0.).child(strong(*name)).child(small_note(*about, cx)))
        });
        let rows: Vec<_> = rows.collect();
        vstack(8.).child(field_label("Who can use it", false, cx)).children(rows)
    }
}

impl Render for SpaceForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let too_long = self.too_long(cx);
        vstack(24.)
            .when(self.new, |d| d.child(self.owner(cx)))
            .child(vstack(6.).child(field_label("Name", true, cx)).child(Input::new(&self.name).aria_label("Name")))
            .child(
                vstack(6.)
                    .child(field_label("Description", false, cx))
                    .child(Input::new(&self.about).aria_label("Description")),
            )
            .child(
                vstack(6.)
                    .child(field_label("Instructions", false, cx))
                    .child(Textarea::new(&self.instructions).aria_label("Instructions"))
                    .when(too_long > 0, |d| d.child(trouble(format!("{too_long} characters too many."), cx))),
            )
            .child(self.role(cx))
            .child(
                hstack(8.)
                    .child(
                        Button::new("save-space")
                            .primary()
                            .label(if self.new { "Create space" } else { "Save changes" })
                            .loading(self.busy)
                            .disabled(!self.is_ready(cx))
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    )
                    .child(
                        Button::new("cancel-space")
                            .label("Cancel")
                            .disabled(self.busy)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(SpaceFormEvent::Cancel))),
                    ),
            )
    }
}
