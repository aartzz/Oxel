//! Compare both complete lists before offering to copy.

use super::*;
use sync::{editing, labels::CopyPlan};

pub(super) fn open(account: u64, repo: String, window: &mut Window, cx: &mut App) {
    let form = cx.new(|cx| Compare::new(account, repo, window, cx));
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.title("Copy labels from another repository").w(px(560.)).child(form.clone())
    });
}

pub(super) struct Compare {
    account: u64,
    repo: String,
    pub(super) input: Entity<InputState>,
    source: Option<String>,
    error: Option<String>,
    pub(super) plan: Option<CopyPlan>,
}

impl Compare {
    pub(super) fn new(account: u64, repo: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("owner/repository"));
        cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Change => {
                this.source = None;
                this.plan = None;
                this.error = None;
                cx.notify()
            }
            InputEvent::PressEnter { .. } => this.compare(cx),
            _ => {}
        })
        .detach();
        cx.subscribe(&hub(cx).clone(), |this, _, event: &Change, cx| {
            if let Change::Page(a, key) = event
                && *a == this.account
                && let Some(source) = &this.source
                && [source, &this.repo].iter().any(|r| editing::labels(r).key() == *key)
            {
                this.load(cx);
            }
        })
        .detach();
        Self { account, repo, input, source: None, error: None, plan: None }
    }

    pub(super) fn compare(&mut self, cx: &mut Context<Self>) {
        let source = self.input.read(cx).value().trim().to_string();
        self.source = None;
        self.plan = None;
        cx.notify();
        let valid = source.split_once('/').is_some_and(|(owner, name)| {
            !owner.is_empty()
                && owner.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && !matches!(name, "" | "." | "..")
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        });
        if !valid {
            self.error = Some("Enter a repository as owner/repository.".into());
            return;
        }
        if source.eq_ignore_ascii_case(&self.repo) {
            self.error = Some("Choose a different repository.".into());
            return;
        }
        for repo in [&source, &self.repo] {
            let age = if matches!(self.all(repo, cx), Ok(Some(_))) { 15 } else { 0 };
            hub(cx).read(cx).engine.want(self.account, editing::labels(repo), Priority::Now, age);
        }
        self.source = Some(source);
        self.load(cx);
    }

    fn all(&self, repo: &str, cx: &App) -> Result<Option<Vec<Label>>, String> {
        let h = hub(cx).read(cx);
        let key = editing::labels(repo).key();
        let state = h.engine.page_state(self.account, &key);
        if state.loading {
            return Ok(None);
        }
        if let Some(error) = state.error {
            return Err(if error.contains("not found") {
                format!("Can't find {repo}. Check its name and your access.")
            } else {
                refused::why(&error)
            });
        }
        let mut rows = vec![];
        for n in 1.. {
            let part = if n == 1 { key.clone() } else { format!("{key}#{n}") };
            let Some(page) = h.store.page(self.account, &part).ok().flatten() else { return Ok(None) };
            rows.extend(
                serde_json::from_str::<Vec<Label>>(&page.body)
                    .map_err(|_| format!("Can't read labels from {repo}."))?,
            );
            if page.next.is_none() {
                break;
            }
        }
        Ok(Some(rows))
    }

    pub(super) fn load(&mut self, cx: &mut Context<Self>) {
        let Some(source) = &self.source else { return };
        self.plan = None;
        self.error = None;
        match (self.all(source, cx), self.all(&self.repo, cx)) {
            (Err(e), _) | (_, Err(e)) => self.error = Some(e),
            (Ok(Some(from)), Ok(Some(to))) => self.plan = Some(CopyPlan::new(&from, &to)),
            _ => {}
        }
        cx.notify();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(plan) = self.plan.take() else { return };
        self.source = None;
        for change in plan.changes() {
            queue(self.account, &self.repo, change, cx)
        }
        window.close_dialog(cx);
    }
}

fn count(n: usize) -> String {
    if n == 1 { "1 label".into() } else { format!("{n} labels") }
}

impl Render for Compare {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let mut body = vstack(12.).child(
            hstack(8.).child(div().flex_1().child(Input::new(&self.input).aria_label("owner/repository"))).child(
                Button::new("compare").label("Compare").on_click(cx.listener(|this, _, _, cx| this.compare(cx))),
            ),
        );
        let mut buttons = hstack(8.)
            .justify_end()
            .child(Button::new("cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)));
        if let Some(error) = &self.error {
            body = body.child(div().text_color(color(p.fg_danger)).child(error.clone()))
        } else if let Some(plan) = &self.plan {
            let mut preview = vstack(8.).id("comparison").max_h(px(320.)).overflow_y_scroll();
            if plan.is_empty() {
                preview = preview.child("Nothing to copy")
            } else {
                preview = preview
                    .child(format!("Adds {}", count(plan.added.len())))
                    .child(hstack(6.).flex_wrap().children(plan.added.iter().map(|l| label_chip(l, p))))
                    .child(format!("Changes {}", count(plan.changed.len())))
                    .children(plan.changed.iter().map(|(old, new)| {
                        hstack(6.)
                            .flex_wrap()
                            .child(label_chip(old, p))
                            .child(octicon(Octicon::ArrowRight, p.fg_muted))
                            .child(label_chip(new, p))
                            .when(old.description != new.description, |d| {
                                d.child(
                                    new.description
                                        .clone()
                                        .filter(|s| !s.is_empty())
                                        .unwrap_or_else(|| "No description".into()),
                                )
                            })
                    }));
                buttons = buttons.child(
                    Button::new("copy")
                        .primary()
                        .label(format!("Copy {}", count(plan.added.len() + plan.changed.len())))
                        .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                );
            }
            body = body
                .child(preview)
                .child(format!("{} are the same already. Labels that only {} has stay.", plan.same, self.repo));
        } else if self.source.is_some() {
            body = body.child("Loading labels…")
        }
        body.child(buttons)
    }
}
