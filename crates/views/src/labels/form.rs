//! Creating and editing one label in place.

use super::*;
use std::hash::{BuildHasher, RandomState};

const COLORS: [&str; 16] = [
    "b60205", "d93f0b", "fbca04", "0e8a16", "006b75", "1d76db", "0052cc", "5319e7", "e99695", "f9d0c4", "fef2c0",
    "c2e0c6", "bfdadc", "c5def5", "bfd4f2", "d4c5f9",
];

pub(crate) fn random_color() -> &'static str {
    COLORS[RandomState::new().hash_one(()) as usize % COLORS.len()]
}

pub(super) struct Form {
    pub(super) old: Option<Label>,
    pub(super) name: Entity<InputState>,
    description: Entity<InputState>,
    hex: Entity<InputState>,
    swatches: bool,
    pub(super) tried: bool,
}

fn expand(text: &str) -> Option<String> {
    let text = text.trim();
    let hex = text.strip_prefix('#').unwrap_or(text);
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        3 => Some(hex.chars().flat_map(|c| [c, c]).collect()),
        6 => Some(hex.into()),
        _ => None,
    }
}

impl Form {
    fn label(&self, cx: &App) -> Label {
        Label {
            name: self.name.read(cx).value().trim().into(),
            description: Some(self.description.read(cx).value().to_string()),
            color: expand(&self.hex.read(cx).value()).unwrap_or_default(),
        }
    }

    fn errors(&self, label: &Label, rows: &[UsedLabel]) -> [Option<&'static str>; 3] {
        let name = if label.name.is_empty() {
            Some("Enter a label name.")
        } else if label.name.chars().count() > 50 {
            Some("Use at most 50 characters.")
        } else if rows.iter().any(|r| {
            self.old.as_ref().is_none_or(|old| old.name != r.label.name)
                && labels::same_name(&r.label.name, &label.name)
        }) {
            Some("Another label has this name.")
        } else {
            None
        };
        [
            name,
            (label.description.as_deref().unwrap_or_default().chars().count() > 100)
                .then_some("Use at most 100 characters."),
            label.color.is_empty().then_some("Use 3 or 6 hex digits."),
        ]
    }
}

impl LabelsPage {
    pub(super) fn edit(&mut self, old: Option<Label>, window: &mut Window, cx: &mut Context<Self>) {
        let mut field = |text: String| {
            let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
            cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify()
                }
            })
            .detach();
            input
        };
        let name = field(old.as_ref().map(|l| l.name.clone()).unwrap_or_default());
        let description = field(old.as_ref().and_then(|l| l.description.clone()).unwrap_or_default());
        let hex = field(format!("#{}", old.as_ref().map(|l| l.color.as_str()).unwrap_or_else(|| random_color())));
        name.read(cx).focus_handle(cx).focus(window, cx);
        self.form = Some(Form { old, name, description, hex, tried: false, swatches: false });
        cx.notify();
    }

    pub(super) fn save(&mut self, cx: &mut Context<Self>) {
        if !self.write {
            return;
        }
        let Some(form) = self.form.as_mut() else { return };
        form.tried = true;
        let label = form.label(cx);
        cx.notify();
        if form.errors(&label, &self.rows).iter().any(Option::is_some) {
            return;
        }
        let Label { name, color, description } = label;
        let description = description.unwrap_or_default();
        let change = match self.form.take().unwrap().old {
            Some(old) => {
                if old.name == name
                    && old.color.eq_ignore_ascii_case(&color)
                    && old.description.unwrap_or_default() == description
                {
                    return;
                }
                LabelChange::Edit { name: old.name, new_name: name, color, description }
            }
            None => LabelChange::Create { name, color, description },
        };
        queue(self.account, &self.repo, change, cx);
    }

    fn paint(&mut self, hex: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = &mut self.form {
            form.swatches = false;
            form.hex.update(cx, |field, cx| field.set_value(format!("#{hex}"), window, cx));
            cx.notify();
        }
    }

    pub(super) fn draw_form(&self, cx: &mut Context<Self>) -> Div {
        let form = self.form.as_ref().unwrap();
        let p = cx.palette();
        let mut label = form.label(cx);
        let errors = form.errors(&label, &self.rows);
        let error =
            |i: usize| errors[i].filter(|_| form.tried).map(|msg| div().text_color(color(p.fg_danger)).child(msg));
        if label.name.is_empty() {
            label.name = "Label preview".into()
        }
        let swatch = |hex: &str| {
            div()
                .size(px(22.))
                .rounded(px(4.))
                .border_1()
                .border_color(color(p.border_default))
                .bg(u32::from_str_radix(hex, 16).map_or(color(p.bg_muted), |n| rgb(n).into()))
        };
        let field = |title: &'static str, input: &Entity<InputState>, i| {
            vstack(6.)
                .flex_1()
                .min_w(px(174.))
                .child(title)
                .child(Input::new(input).aria_label(title))
                .children(error(i))
        };
        let colors = vstack(6.)
            .child("Color")
            .child(
                hstack(6.)
                    .child(
                        swatch(&label.color)
                            .id("swatch")
                            .role(Role::Button)
                            .aria_label("Suggested colors")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(form) = &mut this.form {
                                    form.swatches = !form.swatches;
                                    cx.notify()
                                }
                            })),
                    )
                    .child(div().w(px(106.)).child(Input::new(&form.hex).aria_label("Color")))
                    .child(
                        Button::new("roll")
                            .icon(Octicon::Sync)
                            .accessibility_label("Pick a color")
                            .on_click(cx.listener(|this, _, window, cx| this.paint(random_color(), window, cx))),
                    ),
            )
            .children(error(2));
        vstack(12.)
            .w_full()
            .child(hstack(0.).child(label_chip(&label, p)))
            .child(
                hstack(12.)
                    .items_start()
                    .flex_wrap()
                    .child(field("Label name", &form.name, 0))
                    .child(field("Description (optional)", &form.description, 1))
                    .child(colors),
            )
            .when(form.swatches, |d| {
                d.child(hstack(6.).flex_wrap().justify_end().children(COLORS.into_iter().map(|hex| {
                    swatch(hex)
                        .id(hex)
                        .role(Role::Button)
                        .aria_label(format!("#{hex}"))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| this.paint(hex, window, cx)))
                })))
            })
            .child(
                hstack(8.)
                    .justify_end()
                    .child(Button::new("cancel").label("Cancel").on_click(cx.listener(|this, _, _, cx| {
                        this.form = None;
                        cx.notify()
                    })))
                    .child(
                        Button::new("save-label")
                            .primary()
                            .label(if form.old.is_some() { "Save changes" } else { "Create label" })
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    ),
            )
    }
}
