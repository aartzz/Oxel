use super::*;
use crate::editor::MarkdownEditor;

pub(super) struct Form {
    pub(super) old: Option<Milestone>,
    pub(super) title: Entity<InputState>,
    pub(super) due: Entity<InputState>,
    description: Entity<MarkdownEditor>,
    error: Option<&'static str>,
}

impl Form {
    /// What the page scrolls by, so that links in the preview can lead somewhere.
    pub(super) fn scroll<'a>(&self, cx: &'a App) -> &'a ScrollHandle {
        self.description.read(cx).scroll()
    }
}

fn day(m: &Milestone) -> Option<&str> {
    m.due_on.as_deref()?.get(..10)
}

fn valid(date: &str) -> bool {
    !date.starts_with("0000") && time::parse(&format!("{date}T00:00:00Z")).is_some_and(|t| time::iso_day(t) == date)
}

impl MilestonesPage {
    pub(super) fn edit(&mut self, old: Option<Milestone>, window: &mut Window, cx: &mut Context<Self>) {
        let title = cx.new(|cx| {
            InputState::new(window, cx).default_value(old.as_ref().map(|m| m.title.clone()).unwrap_or_default())
        });
        let due = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("2026-12-31")
                .default_value(old.as_ref().and_then(day).unwrap_or_default().to_owned())
        });
        let text = old.as_ref().and_then(|m| m.description.clone()).unwrap_or_default();
        let description = cx.new(|cx| {
            MarkdownEditor::new(self.account, self.repo.clone(), "Describe this milestone", text, (4, 16), window, cx)
        });
        title.read(cx).focus_handle(cx).focus(window, cx);
        self.form = Some(Form { old, title, due, description, error: None });
        cx.notify()
    }

    pub(super) fn save(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.form.as_mut() else { return };
        let title = f.title.read(cx).value().trim().to_string();
        let date = f.due.read(cx).value().trim().to_string();
        let due = (!date.is_empty()).then_some(date);
        let description = f.description.read(cx).value(cx).to_string();
        f.error = if title.is_empty() {
            Some("Enter a title.")
        } else if self
            .rows
            .iter()
            .any(|m| f.old.as_ref().is_none_or(|old| old.number != m.number) && labels::same_name(&m.title, &title))
        {
            Some("Another milestone has this title.")
        } else if due.as_deref().is_some_and(|s| !valid(s)) {
            Some("Enter a date like 2026-12-31.")
        } else {
            None
        };
        cx.notify();
        if f.error.is_some() {
            return;
        }
        let change = if let Some(m) = &f.old {
            if title == m.title
                && description == m.description.as_deref().unwrap_or_default()
                && due.as_deref() == day(m)
            {
                self.form = None;
                return;
            }
            MilestoneChange::Edit { number: m.number, title, description, due }
        } else {
            MilestoneChange::Create { title, description, due }
        };
        if self.queue(change, cx) {
            self.form = None
        } else if let Some(f) = &mut self.form {
            f.error = Some("Could not save this milestone.")
        }
    }

    pub(super) fn draw_form(&self, cx: &mut Context<Self>) -> Div {
        let f = self.form.as_ref().unwrap();
        vstack(8.)
            .w_full()
            .child("Title")
            .child(Input::new(&f.title).aria_label("Title"))
            .child("Due date")
            .child(Input::new(&f.due).aria_label("Due date"))
            .child("Description")
            .child(f.description.clone())
            .children(f.error.map(|e| div().text_color(color(cx.palette().fg_danger)).child(e)))
            .child(
                hstack(8.)
                    .justify_end()
                    .child(Button::new("cancel").label("Cancel").on_click(cx.listener(|this, _, _, cx| {
                        this.form = None;
                        cx.notify()
                    })))
                    .child(
                        Button::new("save")
                            .primary()
                            .label(if f.old.is_some() { "Save changes" } else { "Create milestone" })
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    ),
            )
    }
}
