//! Runners: machines of one's own that run the jobs of workflows.
//!
//! The token that lets a machine join is never drawn. It's in the commands that are copied, and is
//! gone when this page is left, when it's no longer needed, or after the hour that it lasts.

use github::hooks::Runner;
use gpui_kit::{prelude::*, *};
use sync::{
    Want,
    automation::Change,
    hooks::HookChange,
    permits::{self, Download, Invitation},
};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, DropdownMenu, Input, InputState, Octicon, PopupMenuItem,
    WindowExt, color, octicon,
};

use super::{
    direct::Sent,
    meta,
    rules::confirm,
    values::{ask, cancel, renew, show},
};
use crate::{
    bits::{hstack, strong, tag, vstack},
    hub,
    insights::{Part, Tries, card, missing, scrolled, start},
    refused,
    repos::{small_note, trouble},
};

const HOUR: std::time::Duration = std::time::Duration::from_secs(3600);

fn system(one: &Download) -> String {
    let os = match one.os.as_str() {
        "osx" => "macOS",
        "linux" => "Linux",
        "win" => "Windows",
        other => other,
    };
    format!("{os} · {}", one.architecture)
}

/// What to run on the new machine.
fn commands(one: &Download, repo: &str, token: &str) -> String {
    let Download { download_url: url, filename: file, sha256_checksum: sum, .. } = one;
    let join = format!("--url https://github.com/{repo} --token {token}");
    let lines = if one.os == "win" {
        vec![
            "mkdir actions-runner; cd actions-runner".into(),
            format!("Invoke-WebRequest -Uri {url} -OutFile {file}"),
            format!(
                "if ((Get-FileHash {file} -Algorithm SHA256).Hash -ne '{sum}') {{ throw 'The file is not the right one' }}"
            ),
            format!("Expand-Archive {file} -DestinationPath ."),
            format!("./config.cmd {join}"),
            "./run.cmd".into(),
        ]
    } else {
        // Joined, so that nothing is unpacked if the file isn't the right one.
        vec![
            "mkdir actions-runner && cd actions-runner &&".into(),
            format!("curl -o {file} -L {url} &&"),
            format!("echo \"{sum}  {file}\" | shasum -a 256 -c &&"),
            format!("tar xzf {file} &&"),
            format!("./config.sh {join} &&"),
            "./run.sh".into(),
        ]
    };
    lines.join("\n")
}

enum Invite {
    None,
    Asking,
    Here(Invitation),
    Refused(String),
}

pub(super) struct Runners {
    account: u64,
    repo: String,
    invite: Invite,
    /// Counts invitations, so that an old hour doesn't end a newer one.
    round: usize,
    download: usize,
    tries: Tries,
}

impl Runners {
    pub fn new(account: u64, repo: String, cx: &mut Context<Self>) -> Self {
        let tries = Tries::default();
        let mut this = Self { account, repo, invite: Invite::None, round: 0, download: 0, tries };
        start(&mut this, cx);
        this
    }

    fn invite(&mut self, cx: &mut Context<Self>) {
        if matches!(self.invite, Invite::Asking) {
            return;
        }
        let answer = hub(cx).read(cx).engine.invite_runner(self.account, &self.repo);
        self.invite = Invite::Asking;
        self.round += 1;
        let round = self.round;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = answer.recv().await.unwrap_or_else(|_| Err("Oxel stopped before GitHub answered".into()));
            let _ = this.update(cx, |this, cx| {
                this.invite = result.map_or_else(Invite::Refused, Invite::Here);
                cx.notify();
            });
            cx.background_executor().timer(HOUR).await;
            let _ = this.update(cx, |this, cx| {
                if this.round == round {
                    this.invite = Invite::None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn ask_invite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Not known yet counts as public.
        if meta(self.account, &self.repo, cx).is_some_and(|meta| meta.private) {
            return self.invite(cx);
        }
        let lines = vec![
            "Everybody can see this repository and open a pull request. Its workflows may then run their code on your \
             machine, with everything that machine can reach."
                .into(),
            "GitHub advises against own runners for public repositories. If you need one, use a machine that holds \
             nothing else, and have all runs from outside approved."
                .into(),
        ];
        let view = cx.weak_entity();
        let go = move |_: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |this, cx| this.invite(cx));
        };
        confirm("Add a runner to a public repository?", lines, "Go on", go, window, cx);
    }

    fn downloads(&self, cx: &App) -> Vec<Download> {
        let list = hub(cx).read(cx).saved::<Vec<Download>>(self.account, &permits::downloads(&self.repo));
        list.iter().flat_map(|list| list.iter()).filter(|one| one.is_plain()).cloned().collect()
    }

    fn new_runner(&self, cx: &mut Context<Self>) -> Div {
        let part = card("New runner", "A machine of yours that asks GitHub for jobs. It needs no open port.", cx);
        let asking = matches!(self.invite, Invite::Asking);
        if !matches!(self.invite, Invite::Here(_)) {
            let why = if let Invite::Refused(why) = &self.invite {
                Some(refused::sentence(&refused::why(why)))
            } else {
                None
            };
            let new = Button::new("new-runner").label("Get the commands").loading(asking).disabled(asking);
            let new = new.on_click(cx.listener(|this, _, window, cx| this.ask_invite(window, cx)));
            return part.child(hstack(0.).child(new)).children(why.map(|why| trouble(why, cx)));
        }
        let all = self.downloads(cx);
        let Some(one) = all.get(self.download).or(all.first()) else {
            return part.child(small_note("Loading what the runner starts from…", cx));
        };
        let (view, now) = (cx.weak_entity(), self.download);
        let names: Vec<_> = all.iter().map(system).collect();
        let pick = Button::new("runner-system").label(system(one)).dropdown_caret(true);
        let pick = pick.accessibility_label("System of the machine").dropdown_menu(move |mut menu, _, _| {
            for (i, name) in names.iter().enumerate() {
                let view = view.clone();
                menu = menu.item(PopupMenuItem::new(name.clone()).checked(i == now).on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.download = i;
                        cx.notify();
                    });
                }));
            }
            menu
        });
        let copied = one.clone();
        let copy = Button::new("runner-copy").primary().icon(Octicon::Copy).label("Copy the commands");
        let copy = copy.on_click(cx.listener(move |this, _, _, cx| {
            if let Invite::Here(invitation) = &this.invite {
                let text = commands(&copied, &this.repo, invitation.token.reveal());
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
        }));
        let done = Button::new("runner-done").label("Done").on_click(cx.listener(|this, _, _, cx| {
            this.invite = Invite::None;
            cx.notify();
        }));
        let p = cx.palette();
        let lines = commands(one, &self.repo, "••••••••");
        let code = div().p(px(12.)).rounded(px(6.)).bg(color(p.bg_muted)).font_family(cx.look().code_font.clone());
        let code = code.text_size(px(12.)).children(lines.lines().map(|line| div().child(line.to_string())));
        let about = "The dots stand for a token that lets a machine join for one hour. It is only in what you copy, and \
                     isn't saved. Run the commands on the new machine, as a user that isn't an administrator.";
        part.child(hstack(0.).child(pick))
            .child(code)
            .child(small_note(about, cx))
            .child(hstack(8.).flex_wrap().child(copy).child(done))
    }

    fn row(&self, runner: &Runner, cx: &App) -> Div {
        let p = cx.palette();
        let (state, text, border) = match (runner.status == "online", runner.busy) {
            (true, true) => ("Busy", p.fg_attention, p.fg_attention),
            (true, false) => ("Idle", p.fg_success, p.fg_success),
            (false, _) => ("Offline", p.fg_muted, p.border_default),
        };
        let once = runner.ephemeral.then(|| tag("One job only", p.fg_muted, p.border_default).flex_none());
        let labels: Vec<_> = runner.labels.iter().map(|label| label.name.as_str()).collect();
        let words = vstack(2.).flex_1().min_w_0().child(
            hstack(8.)
                .flex_wrap()
                .child(strong(runner.name.clone()))
                .child(tag(state, text, border).flex_none())
                .children(once),
        );
        let words = words.child(small_note(format!("Labels: {}", labels.join(", ")), cx));
        let (account, name, busy) = (self.account, runner.name.clone(), runner.busy);
        let change = Change::Hook { repo: self.repo.clone(), change: HookChange::DropRunner(runner.id) };
        let (repo, one) = (self.repo.clone(), runner.clone());
        let edit = Button::new(("runner-labels", runner.id)).label("Edit labels").on_click(move |_, window, cx| {
            let view = cx.new(|cx| Labels::new(account, repo.clone(), &one, window, cx));
            show(format!("Edit labels for {}", one.name), view, |labels| labels.sent.busy(), window, cx);
        });
        let away = Button::new(("runner-away", runner.id)).icon(Octicon::Trash).ghost();
        let away = away.accessibility_label(format!("Remove {name}")).on_click(move |_, window, cx| {
            let mut lines: Vec<String> = vec![];
            lines.extend(busy.then(|| "It is running a job right now.".into()));
            lines.push("Jobs that need its labels wait until another runner has them.".into());
            lines.push("The machine gets no more jobs. To bring it back, it has to join again.".into());
            ask(format!("Remove {name}?"), lines, "Remove", account, change.clone(), None, window, cx);
        });
        let row = hstack(12.).py(px(10.)).border_t_1().border_color(color(p.border_muted));
        row.child(octicon(Octicon::Server, p.fg_muted).flex_none()).child(words).child(edit).child(away)
    }
}

struct Labels {
    account: u64,
    repo: String,
    id: u64,
    fixed: Vec<String>,
    before: Vec<String>,
    custom: Vec<String>,
    field: Entity<InputState>,
    sent: Sent,
}

fn wrong_label(name: &str, fixed: &[String], custom: &[String]) -> Option<&'static str> {
    if name.is_empty() {
        Some("Enter a label.")
    } else if name.chars().count() > 256 {
        Some("Use at most 256 characters.")
    } else if name.contains(',') {
        Some("Leave out commas.")
    } else if fixed.iter().chain(custom).any(|s| s.to_lowercase() == name.to_lowercase()) {
        Some("This label is already here.")
    } else {
        None
    }
}

impl Labels {
    fn new(account: u64, repo: String, runner: &Runner, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder("New label"));
        cx.observe(&field, |_, _, cx| cx.notify()).detach();
        let (mut fixed, mut custom) = (vec![], vec![]);
        for label in &runner.labels {
            if label.kind == "custom" {
                custom.push(label.name.clone());
            } else {
                fixed.push(label.name.clone());
            }
        }
        Self { account, repo, id: runner.id, fixed, before: custom.clone(), custom, field, sent: Sent::Idle }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let account = self.account;
        let change =
            Change::Hook { repo: self.repo.clone(), change: HookChange::SetRunnerLabels(self.id, self.custom.clone()) };
        let touches = change.touches();
        let answer = hub(cx).read(cx).engine.automate(account, change);
        self.sent = Sent::Busy;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = answer.recv().await.unwrap_or_else(|_| Err("Oxel stopped before GitHub answered".into()));
            let _ = cx.update(|_, cx| renew(account, touches, cx));
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(_) => window.close_dialog(cx),
                Err(why) => {
                    this.sent = Sent::Refused(why);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

impl Render for Labels {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.sent.busy();
        let p = cx.palette();
        let fixed = self.fixed.iter().map(|name| tag(name.clone(), p.fg_muted, p.border_default));
        let mut chips = hstack(6.).flex_wrap().children(fixed);
        for (i, name) in self.custom.iter().enumerate() {
            let remove = Button::new(("remove-label", i))
                .ghost()
                .icon(Octicon::X)
                .disabled(busy)
                .accessibility_label(format!("Remove {name}"));
            let remove = remove.on_click(cx.listener(move |this, _, _, cx| {
                this.custom.remove(i);
                cx.notify();
            }));
            chips = chips.child(
                hstack(4.)
                    .border_1()
                    .rounded(px(12.))
                    .border_color(color(p.border_default))
                    .pl(px(8.))
                    .child(name.clone())
                    .child(remove),
            );
        }
        let text = self.field.read(cx).value();
        let name = text.trim().to_owned();
        let wrong = wrong_label(&name, &self.fixed, &self.custom);
        let add = Button::new("add-label").label("Add").disabled(busy || wrong.is_some()).on_click(cx.listener(
            move |this, _, window, cx| {
                this.custom.push(name.clone());
                this.field.update(cx, |field, cx| field.set_value("", window, cx));
                cx.notify();
            },
        ));
        let input = Input::new(&self.field).aria_label("New label").disabled(busy);
        let same = self.custom.len() == self.before.len() && self.custom.iter().all(|s| self.before.contains(s));
        let save = Button::new("save-labels")
            .primary()
            .label("Save")
            .disabled(busy || same || !text.trim().is_empty())
            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx)));
        vstack(12.)
            .child(chips)
            .child(hstack(8.).child(div().flex_1().child(input)).child(add))
            .children(wrong.filter(|_| !text.is_empty()).map(|why| trouble(why, cx)))
            .children(self.sent.shown(cx))
            .child(hstack(8.).justify_end().child(cancel(busy)).child(save))
    }
}

impl Part for Runners {
    fn account(&self) -> u64 {
        self.account
    }

    fn fresh(&self) -> u64 {
        super::FRESH
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        vec![permits::runners(&self.repo), permits::downloads(&self.repo)]
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Runners {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = match permits::saved_runners(&hub(cx).read(cx).store, self.account, &self.repo) {
            None => missing(self, &permits::runners(&self.repo), "GitHub doesn't offer runners here.", cx),
            Some(list) => {
                let none = list.is_empty().then(|| small_note("There are none. Jobs run on GitHub's machines.", cx));
                let rows = list.iter().map(|runner| self.row(runner, cx));
                card("Runners", "Machines of your own that run jobs.", cx)
                    .children(none)
                    .children(rows)
                    .into_any_element()
            }
        };
        scrolled("runners-settings", vstack(24.).child(list).child(self.new_runner(cx)))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn labels_are_checked_against_both_kinds() {
        let check = |s: &str| wrong_label(s, &["Linux".into()], &["Gpu".into()]);
        for bad in ["", "a,b", "linux", "GPU", &"a".repeat(257)] {
            assert!(check(bad).is_some());
        }
        assert_eq!(check(&"é".repeat(256)), None);
    }

    #[test]
    fn a_download_cannot_add_to_the_commands() {
        let one = Download {
            os: "linux".into(),
            download_url: "https://example.com/a.tar.gz".into(),
            filename: "a.tar.gz".into(),
            sha256_checksum: "0f".into(),
            ..Default::default()
        };
        assert!(
            one.is_plain() && commands(&one, "o/r", "T").contains("./config.sh --url https://github.com/o/r --token T")
        );
        for bad in ["a;rm", "a b", "$(x)", "", "a\"b"] {
            assert!(!Download { filename: bad.into(), ..one.clone() }.is_plain(), "{bad}");
        }
    }
}
