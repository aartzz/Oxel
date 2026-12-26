//! "Why can't I push?": the rules of one branch in words, for everyone who can read the repository.

use github::models::Repository;
use gpui_kit::{prelude::*, *};
use serde_json::Value;
use sync::{Priority, Want, code, rulesets as rs};
use ui::{ActiveLook, Button, Octicon, WindowExt, color, octicon};

use crate::{
    Route,
    bits::{hstack, strong, vstack},
    hub,
    insights::{Part, Tries, missing, start},
    repo_settings::in_words,
    repos::small_note,
    route::SettingsTab,
};

/// Why someone asks for the rules.
pub(crate) enum Why {
    /// They want to push. With what GitHub said, if it stopped a push.
    Push(Vec<String>),
    /// A pull request can't be merged.
    Merge,
}

/// Opens the rules of a branch.
pub(crate) fn open(account: u64, repo: &str, branch: &str, why: Why, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        let (repo, branch) = (repo.to_string(), branch.to_string());
        let mut this = BranchRules { account, repo, branch, why, tries: Tries::default() };
        start(&mut this, cx);
        // Someone may have changed the rules a minute ago, which is why this is asked.
        let engine = &hub(cx).read(cx).engine;
        for want in [rs::branch_rules(&this.repo, &this.branch), rs::update_rule(&this.repo, &this.branch)] {
            engine.want(account, want, Priority::Now, 30);
        }
        this
    });
    let title = format!("Rules of {branch}");
    let width = (window.viewport_size().width - px(32.)).min(px(560.));
    window.open_dialog(cx, move |dialog, _, _| dialog.title(title.clone()).w(width).child(view.clone()));
}

struct BranchRules {
    account: u64,
    repo: String,
    branch: String,
    why: Why,
    tries: Tries,
}

/// What the rules come down to for someone who wants to push.
fn verdict(archived: bool, can_push: bool, kinds: &[&str]) -> &'static str {
    let has = |kind| kinds.contains(&kind);
    if archived {
        "This repository is archived, so nobody can push to it."
    } else if !can_push {
        "You can read this repository, but not push to it. Fork it, push there, and open a pull request."
    } else if has("pull_request") || has("merge_queue") {
        "This branch changes only through pull requests. Push to another branch and open one from there."
    } else if has("update") {
        "Only people who may bypass the rules can push to this branch."
    } else if kinds.is_empty() {
        "No rule stops a push to this branch."
    } else {
        "You can push to this branch, as long as the commits follow these rules."
    }
}

impl BranchRules {
    fn meta(&self, cx: &App) -> Option<std::rc::Rc<Repository>> {
        hub(cx).read(cx).saved::<Repository>(self.account, &code::repository(&self.repo))
    }
}

impl Part for BranchRules {
    fn account(&self) -> u64 {
        self.account
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        vec![
            rs::branch_rules(&self.repo, &self.branch),
            rs::update_rule(&self.repo, &self.branch),
            code::repository(&self.repo),
        ]
    }

    fn reload(&mut self, _: &mut Context<Self>) {}

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for BranchRules {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let refused = match &self.why {
            Why::Push(refused) => refused.as_slice(),
            Why::Merge => &[],
        };
        let refused = (!refused.is_empty()).then(|| {
            let lines = refused.iter().map(|why| {
                let why = div().flex_1().min_w_0().child(why.clone());
                hstack(8.).items_start().child(octicon(Octicon::XCircle, p.fg_danger).flex_none().mt(px(2.))).child(why)
            });
            vstack(8.).child(strong("GitHub refused the push")).children(lines)
        });

        let want = rs::branch_rules(&self.repo, &self.branch);
        let body = match hub(cx).read(cx).saved::<Vec<Value>>(self.account, &want) {
            None => missing(self, &want, "No rule holds for this branch.", cx),
            Some(rules) => {
                let older = hub(cx).read(cx).saved::<Value>(self.account, &rs::update_rule(&self.repo, &self.branch));
                let older = older.map(|a| rs::update_rule_words(&a["repository"]["ref"]["refUpdateRule"]));
                let older = older.unwrap_or_default();
                let mut kinds: Vec<&str> = rules.iter().filter_map(|rule| rule["type"].as_str()).collect();
                kinds.extend(older.iter().map(|(id, ..)| *id));
                let says = match self.why {
                    Why::Merge if kinds.is_empty() => Some("GitHub doesn't name a rule of this branch."),
                    Why::Merge => Some("These rules have to hold before anything is merged into this branch."),
                    Why::Push(_) => self.meta(cx).map(|meta| verdict(meta.archived, meta.permissions.push, &kinds)),
                };
                let older = (!older.is_empty()).then(|| {
                    let rows = older.into_iter().map(|(_, says, details)| {
                        let details = details.into_iter().map(|line| small_note(line, cx));
                        let words = vstack(2.).flex_1().min_w_0().child(says).children(details);
                        hstack(8.)
                            .items_start()
                            .child(octicon(Octicon::Shield, p.fg_muted).flex_none().mt(px(2.)))
                            .child(words)
                    });
                    vstack(10.).child(strong("Branch protection")).children(rows)
                });
                let sets = (!rules.is_empty())
                    .then(|| vstack(10.).child(strong("Rulesets")).child(in_words(rs::without_repeats(&rules), cx)));
                vstack(16.).children(says).children(sets).children(older).into_any_element()
            }
        };

        let (account, repo) = (self.account, self.repo.clone());
        let all = Button::new("all-rules").label("All rules").on_click(move |e, window, cx| {
            window.close_dialog(cx);
            let route = Route::RepoSettings { repo: repo.clone(), page: SettingsTab::Rules };
            let background = e.modifiers().secondary(cx);
            hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, background, cx));
        });
        let height = (window.viewport_size().height - px(220.)).min(px(480.));
        let content = vstack(16.).children(refused).child(body);
        let scroll = div().id("branch-rules").max_h(height).overflow_y_scroll().child(content);
        let foot = hstack(8.).pt(px(12.)).border_t_1().border_color(color(p.border_muted)).justify_end().child(all);
        vstack(12.).py(px(8.)).child(scroll).child(foot)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn the_verdict_names_what_stops_a_push_first() {
        assert!(verdict(true, true, &["pull_request"]).contains("archived"));
        assert!(verdict(false, false, &["pull_request"]).contains("Fork it"));
        assert!(verdict(false, true, &["deletion", "pull_request"]).contains("another branch"));
        assert!(verdict(false, true, &["update"]).contains("bypass"));
        assert!(verdict(false, true, &["deletion"]).contains("as long as"));
        assert!(verdict(false, true, &[]).starts_with("No rule"));
    }
}
