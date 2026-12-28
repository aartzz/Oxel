//! Local reports and the request budgets of the current account.

use std::{fs, path::Path};

use github::models::RateLimits;
use gpui_kit::{base::SelectableText, prelude::*, *};
use report::crash::Report;
use sync::{Priority, Want};
use ui::{ActiveLook, Button, Disableable, color, time};

use super::rows::{card, group, page};
use crate::{
    Route,
    bits::{hstack, vstack},
    code::format_bytes,
    create, hub,
    updates::{HOME, VERSION},
};

struct Local {
    reports: Vec<Report>,
    about: String,
    log: String,
}

fn bytes(path: &Path) -> u64 {
    let Ok(info) = fs::symlink_metadata(path) else { return 0 };
    if info.is_file() {
        return info.len();
    }
    if !info.is_dir() {
        return 0;
    }
    fs::read_dir(path).into_iter().flatten().flatten().map(|entry| bytes(&entry.path())).sum()
}

fn read(home: &Path) -> Local {
    let db = ["oxel.db", "oxel.db-wal", "oxel.db-shm"].map(|file| bytes(&home.join(file))).iter().sum();
    let cache = bytes(&home.join("images")) + bytes(&home.join("attachments"));
    let logs = home.join("logs");
    let about = format!(
        "Oxel {VERSION}\nCommit {}\nSystem {}\nDatabase {}\nImages and files {}\nLog {}",
        report::commit(),
        report::system(),
        format_bytes(db),
        format_bytes(cache),
        format_bytes(report::log::size(&logs))
    );
    Local { reports: report::crash::reports(&home.join("crashes")), about, log: report::log::text(&logs) }
}

fn when(seconds: i64) -> String {
    let clock = seconds.rem_euclid(86400);
    format!("{} {:02}:{:02} UTC", time::iso_day(seconds), clock / 3600, clock / 60 % 60)
}

fn limits() -> Want {
    Want::One("/rate_limit".into())
}

pub struct Diagnostics {
    local: Option<Local>,
    account: Option<u64>,
}

impl Diagnostics {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let h = hub(cx).read(cx);
        let home = h.engine.home().to_owned();
        let account = h.main_account().map(|a| a.id);
        if let Some(id) = account {
            h.engine.want(id, limits(), Priority::Now, 0);
        }
        let task = cx.background_spawn(async move { read(&home) });
        cx.spawn(async move |this, cx| {
            let local = task.await;
            let _ = this.update(cx, |this, cx| {
                this.local = Some(local);
                cx.notify();
            });
        })
        .detach();
        Self { local: None, account }
    }

    fn budgets(&self, cx: &App) -> String {
        let h = hub(cx).read(cx);
        let Some(account) = h.main_account() else { return "Not signed in".into() };
        if self.account != Some(account.id) {
            return "Reopen Diagnostics for this account.".into();
        }
        let want = limits();
        let state = h.engine.page_state(account.id, &want.key());
        if state.loading {
            return "Loading…".into();
        }
        let Some(answer) = h.saved::<RateLimits>(account.id, &want).filter(|_| state.error.is_none()) else {
            return "Failed to load GitHub's limits.".into();
        };
        let r = &answer.resources;
        [("Core", &r.core), ("Search", &r.search), ("GraphQL", &r.graphql)]
            .map(|(name, n)| format!("{name}  {} left of {}, resets {}", n.remaining, n.limit, when(n.reset)))
            .join("\n")
    }

    fn issue(text: &str, cx: &mut App) {
        let Some(account) = hub(cx).read(cx).main_account().map(|a| a.id) else { return };
        let block = format!("```\n{}\n```", text.trim_end_matches('\n'));
        create::add_to_issue_draft(account, HOME, &block, cx);
        hub(cx).clone().update(cx, |h, cx| h.open(account, Route::NewIssue(HOME.into()), false, cx));
    }

    fn report(&self, i: usize, r: &Report, cx: &Context<Self>) -> Div {
        let p = cx.palette();
        let text = r.text.clone();
        let open = Button::new(("draft-report", i))
            .small()
            .label("Open an issue with it")
            .disabled(hub(cx).read(cx).main_account().is_none())
            .on_click(move |_, _, cx| Self::issue(&text, cx));
        let copy = copy(("copy-report", i), "Copy", r.text.clone());
        let path = r.path.clone();
        let delete =
            Button::new(("delete-report", i)).small().label("Delete").on_click(cx.listener(move |this, _, _, cx| {
                if fs::remove_file(&path).is_ok()
                    && let Some(local) = &mut this.local
                {
                    local.reports.retain(|r| r.path != path);
                    cx.notify();
                }
            }));
        let body = card(12., p.bg_muted, p.border_muted, div())
            .font_family(cx.look().code_font.clone())
            .text_size(px(12.))
            .cursor_text()
            .child(SelectableText::new(("report", i), r.text.clone()));
        // Above the text, which is longer than the window.
        let head =
            hstack(8.).flex_wrap().child(div().flex_1().child(when(r.time))).child(open).child(copy).child(delete);
        vstack(8.).child(head).child(body)
    }
}

fn copy(id: impl Into<ElementId>, label: &'static str, text: String) -> Button {
    Button::new(id)
        .small()
        .label(label)
        .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())))
}

impl Render for Diagnostics {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(local) = &self.local else {
            return page("diagnostics", [group("About this copy", cx).child("Loading…")], cx);
        };
        let budgets = self.budgets(cx);
        let summary = format!("{}\n\nGitHub's limits\n{budgets}", local.about);
        let mut groups = vec![hstack(8.).justify_end().child(copy("copy-about", "Copy", summary))];
        if !local.reports.is_empty() {
            groups.push(
                group("Crash reports", cx)
                    .child(
                        div()
                            .text_color(color(cx.palette().fg_muted))
                            .child("Reports stay on this computer and hold no names, titles or tokens."),
                    )
                    .children(local.reports.iter().enumerate().map(|(i, r)| self.report(i, r, cx))),
            );
        }
        groups.push(group("About this copy", cx).child(local.about.clone()).child(hstack(8.).child(copy(
            "copy-log",
            "Copy the log",
            local.log.clone(),
        ))));
        groups.push(group("GitHub's limits", cx).child(budgets));
        page("diagnostics", groups, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{code::testing, route::AppSettings, settings_page::SettingsPage};
    use core::prelude::v1::test;

    #[gpui_kit::test]
    fn reports_are_local_even_when_signed_out(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        fs::create_dir(home.join("crashes")).unwrap();
        fs::write(home.join("crashes/1000-42-0.txt"), "first").unwrap();
        fs::write(home.join("crashes/2000-42-1.txt"), "second").unwrap();
        fs::write(home.join("crashes/3000-notes.txt"), "private").unwrap();
        let store = std::sync::Arc::new(store::Store::open(&home.join("oxel.db")).unwrap());
        testing::start(store, home, cx);
        let page = cx.add_window(|window, cx| SettingsPage::new(AppSettings::Diagnostics, window, cx));
        cx.run_until_parked();
        page.update(cx, |page, _, cx| {
            let view = page.made[0].1.clone().downcast::<Diagnostics>().unwrap();
            let diagnostics = view.read(cx);
            let local = diagnostics.local.as_ref().unwrap();
            assert_eq!(local.reports.len(), 2);
            assert_eq!(local.reports[0].text, "second");
            assert_eq!(diagnostics.budgets(cx), "Not signed in");
            assert!(!local.about.contains(home.to_str().unwrap()));
            Diagnostics::issue("second", cx);
            assert!(hub(cx).read(cx).store.settings_starting_with("new-issue:").unwrap().is_empty());
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn opening_an_issue_only_writes_a_draft(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let github = testing::demo(dir.path(), cx);
        let page = cx.add_window(|window, cx| SettingsPage::new(AppSettings::Diagnostics, window, cx));
        testing::until(cx, "limits", |cx| {
            page.update(cx, |page, _, cx| {
                let view = page.made[0].1.clone().downcast::<Diagnostics>().unwrap();
                view.read(cx).budgets(cx).contains("4800 left of 5000")
            })
            .unwrap()
        });
        assert_eq!(github.requests().iter().filter(|r| r.path == "/rate_limit").count(), 1);
        github.clear_requests();
        cx.update(|cx| Diagnostics::issue("report\n", cx));
        cx.run_until_parked();
        cx.read(|cx| {
            let store = &hub(cx).read(cx).store;
            let draft: serde_json::Value = store.setting("new-issue:1:froziiik/Oxel").unwrap().unwrap();
            assert_eq!(draft["body"], "```\nreport\n```\n");
            assert!(store.outbox(None).unwrap().is_empty());
        });
        // The engine may ask for the inbox meanwhile, but nothing is sent.
        let sent = |r: &testkit::Recorded| {
            if r.path == "/graphql" { r.body.contains("mutation") } else { r.method != "GET" }
        };
        assert!(!github.requests().iter().any(sent));
    }
}
