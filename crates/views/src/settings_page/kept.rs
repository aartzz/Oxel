//! Repositories that stay readable offline: what is kept of each, how old and how big it is.

use std::collections::HashMap;

use gpui_kit::{prelude::*, *};
use store::Change;
use sync::pins::{Keep, PinState};
use ui::{ActiveLook, Button, Checkbox, Disableable, Input, InputEvent, InputState, Octicon, color, octicon, time};

use super::rows::group;
use crate::{
    bits::{hstack, strong, vstack},
    code::format_bytes,
    hub,
};

struct Row {
    account: u64,
    login: String,
    repo: String,
    keeps: Vec<Keep>,
    /// When the part that waited longest was brought up to date.
    synced_at: Option<u64>,
    state: PinState,
}

pub struct Kept {
    rows: Vec<Row>,
    sizes: HashMap<(u64, String), (usize, u64)>,
    input: Entity<InputState>,
    error: Option<String>,
}

fn name(keep: Keep) -> &'static str {
    match keep {
        Keep::Open => "Open issues and pull requests",
        Keep::Closed => "The last 100 closed",
        Keep::Discussions => "Discussions",
        Keep::Releases => "Releases",
        Keep::Wiki => "Wiki",
        Keep::Front => "Front page and list of files",
    }
}

/// What is kept unless something else is chosen.
pub const USUAL: [Keep; 3] = [Keep::Open, Keep::Releases, Keep::Front];

/// `owner/name` from what was typed or pasted.
fn repo_in(typed: &str) -> Option<String> {
    let typed = typed.trim().trim_end_matches('/').trim_end_matches(".git");
    let typed = typed.strip_prefix("https://github.com/").unwrap_or(typed);
    let mut parts = typed.split('/');
    let (owner, repo) = (parts.next()?, parts.next()?);
    let fine = |part: &str| {
        !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    (fine(owner) && fine(repo)).then(|| format!("{owner}/{repo}"))
}

impl Kept {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("owner/repository"));
        cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
            InputEvent::PressEnter { .. } => this.add(cx),
            InputEvent::Change => {
                this.error = None;
                cx.notify();
            }
            _ => {}
        })
        .detach();
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| {
            if matches!(change, Change::Pins | Change::Accounts) {
                this.reload(cx);
            }
        })
        .detach();
        let mut this = Self { rows: vec![], sizes: HashMap::new(), input, error: None };
        this.reload(cx);
        this
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let (store, engine) = (hub(cx).read(cx).store.clone(), hub(cx).read(cx).engine.clone());
        let hub = hub(cx).read(cx);
        let mut rows: Vec<Row> = vec![];
        for pin in store.pins().unwrap_or_default() {
            let Some(keep) = Keep::from_id(&pin.what) else { continue };
            if let Some(row) = rows.iter_mut().find(|row| row.account == pin.account && row.repo == pin.repo) {
                row.keeps.push(keep);
                row.synced_at = row.synced_at.min(pin.synced_at);
            } else if let Some(account) = hub.account(pin.account) {
                let state = engine.pin_state(pin.account, &pin.repo);
                let login = account.login.clone();
                let synced_at = pin.synced_at;
                rows.push(Row { account: pin.account, login, repo: pin.repo, keeps: vec![keep], synced_at, state });
            }
        }
        self.rows = rows;
        cx.notify();
        // Only when nothing is on its way: measuring reads the whole cache.
        if self.rows.iter().any(|row| row.state.working) {
            return;
        }
        let repos: Vec<_> = self.rows.iter().map(|row| (row.account, row.repo.clone())).collect();
        let work = cx.background_spawn(async move {
            repos.into_iter().filter_map(|id| Some((id.clone(), store.pin_size(id.0, &id.1).ok()?))).collect()
        });
        cx.spawn(async move |this, cx| {
            let sizes = work.await;
            let _ = this.update(cx, |this, cx| {
                this.sizes = sizes;
                cx.notify();
            });
        })
        .detach();
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        let typed = self.input.read(cx).value().to_string();
        let hub = hub(cx).read(cx);
        match (repo_in(&typed), hub.main_account()) {
            (Some(repo), Some(account)) => {
                for keep in USUAL {
                    let _ = hub.engine.keep(account.id, &repo, keep, true);
                }
            }
            (None, _) => self.error = Some("Write it as owner/repository".into()),
            (_, None) => self.error = Some("Sign in first".into()),
        }
        cx.notify();
    }

    fn row(&self, i: usize, row: &Row, cx: &App) -> Div {
        let p = cx.palette();
        let muted = |text: String| div().text_size(px(12.)).text_color(color(p.fg_muted)).child(text);
        let size = self.sizes.get(&(row.account, row.repo.clone()));
        let size = size.map(|(pages, bytes)| {
            format!(" · {pages} {} · {}", if *pages == 1 { "page" } else { "pages" }, format_bytes(*bytes))
        });
        let age = match row.synced_at {
            None => "Not complete yet".to_string(),
            Some(at) => format!("Up to date {}", time::ago_unix(at as i64, time::now())),
        };
        let age = if row.state.working { "Loading…".into() } else { age };
        let about = format!("@{} · {age}{}", row.login, size.unwrap_or_default());
        let (account, repo) = (row.account, row.repo.clone());
        let update = Button::new(("pin-update", i))
            .small()
            .label("Update now")
            .accessibility_label(format!("Update {} now", row.repo))
            .disabled(row.state.working)
            .on_click(move |_, _, cx| hub(cx).read(cx).engine.update_pin(account, &repo));
        let (repo, keeps) = (row.repo.clone(), row.keeps.clone());
        let remove = Button::new(("pin-remove", i))
            .small()
            .label("Stop keeping")
            .accessibility_label(format!("Stop keeping {}", row.repo))
            .on_click(move |_, _, cx| {
                for keep in &keeps {
                    let _ = hub(cx).read(cx).engine.keep(account, &repo, *keep, false);
                }
            });
        let boxes = Keep::ALL.into_iter().enumerate().map(|(n, keep)| {
            let repo = row.repo.clone();
            let on = row.keeps.contains(&keep);
            // The last one goes with "Stop keeping", so that a row doesn't vanish under the mouse.
            let last = on && row.keeps.len() == 1;
            Checkbox::new(("pin-keep", i * Keep::ALL.len() + n)).label(name(keep)).checked(on).disabled(last).on_change(
                move |on: &bool, _, cx| {
                    let _ = hub(cx).read(cx).engine.keep(account, &repo, keep, *on);
                },
            )
        });
        vstack(8.)
            .child(
                hstack(8.)
                    .child(octicon(Octicon::Repo, p.fg_muted))
                    .child(vstack(0.).flex_1().min_w_0().child(strong(row.repo.clone())).child(muted(about)))
                    .child(update)
                    .child(remove),
            )
            .children(row.state.trouble.clone().map(muted))
            .child(hstack(16.).flex_wrap().children(boxes))
    }
}

impl Render for Kept {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let note = "Kept up to date once an hour with what GitHub's hourly limit leaves over, not below 30% battery \
                    or on a hotspot. Nothing of them is thrown away for being old.";
        let add = Button::new("pin-add").label("Keep").on_click(cx.listener(|this, _, _, cx| this.add(cx)));
        group("Repositories kept offline", cx)
            .child(div().text_color(color(p.fg_muted)).child(note))
            .children(self.rows.iter().enumerate().map(|(i, row)| self.row(i, row, cx)))
            .child(
                hstack(8.)
                    .child(div().w(px(280.)).child(Input::new(&self.input).aria_label("Repository to keep offline")))
                    .child(add),
            )
            .children(self.error.clone().map(|error| div().text_color(color(p.fg_danger)).child(error)))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn a_repository_is_found_in_what_was_pasted() {
        for typed in ["acme/rocket", " https://github.com/acme/rocket/ ", "https://github.com/acme/rocket.git"] {
            assert_eq!(repo_in(typed).as_deref(), Some("acme/rocket"));
        }
        assert_eq!(repo_in("https://github.com/acme/rocket/issues/3").as_deref(), Some("acme/rocket"));
        for typed in ["", "rocket", "acme/", "acme/ro cket"] {
            assert_eq!(repo_in(typed), None);
        }
    }

    #[gpui_kit::test]
    fn a_repository_can_be_kept_and_let_go(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        crate::code::testing::install(dir.path(), cx);
        let page = crate::code::testing::Opened::new(cx, Kept::new);
        page.update(cx, |this, window, cx| {
            this.input.update(cx, |input, cx| input.set_value("acme/rocket", window, cx));
            this.add(cx);
        });
        cx.run_until_parked();
        page.update(cx, |this, _, cx| {
            assert_eq!((this.rows.len(), this.rows[0].keeps.len(), this.rows[0].synced_at), (1, 3, None));
            for keep in USUAL {
                hub(cx).read(cx).engine.keep(1, "acme/rocket", keep, false).unwrap();
            }
        });
        cx.run_until_parked();
        page.update(cx, |this, _, _| assert!(this.rows.is_empty()));
    }
}
