//! The box that turns a change into a commit: a message, and where it goes.

use github::{editing::Branch, profile::MyForks};
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{
    Action, Priority,
    commit::{Commit, FileChange, MOVED_ON},
    editing as lists,
    files::Editing,
    repos::{self as wants, NewFork},
};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, Input, InputEvent, InputState, Octicon, Radio, Textarea,
    TextareaState, WindowExt, color, octicon,
};

use super::text::free_branch;
use crate::{
    bits::{hstack, strong, vstack},
    hub, refused,
    repos::{field_label, fork::my_fork, outcome, small_note, trouble},
    sign_in::SignInAgain,
};

gpui_kit::actions!(commit_box, [Send]);

pub(crate) fn keys() -> Vec<crate::keys::Key> {
    use crate::keys::key;
    vec![
        key("cmd-enter", Send, Some("CommitBox"), "Send", "Commit"),
        key("cmd-enter", Send, Some("CommitBox > Input"), "Send", "Commit"),
    ]
}

/// What is about to happen, before the user named it.
pub struct Plan {
    pub account: u64,
    pub repo: String,
    pub branch: String,
    /// The commit that the change was made on.
    pub base: String,
    pub files: Vec<FileChange>,
    /// What the commit is called if the user calls it nothing.
    pub says: String,
}

/// Where a commit went.
#[derive(Debug, Clone, PartialEq)]
pub struct Landed {
    /// The repository that has it, which can be a fork.
    pub repo: String,
    pub branch: String,
    /// It waits for a pull request, because it isn't where the user started from.
    pub suggested: bool,
}

pub enum CommitEvent {
    Done(Landed),
    /// Somebody else changed the same files meanwhile.
    MovedOn,
}

pub struct CommitForm {
    plan: Plan,
    login: String,
    can_push: bool,
    protected: bool,
    message: Entity<InputState>,
    body: Entity<TextareaState>,
    /// Straight to the branch, without a pull request.
    direct: bool,
    name: Entity<InputState>,
    named: bool,
    asked: Option<(u64, Landed)>,
    error: Option<String>,
}

impl EventEmitter<CommitEvent> for CommitForm {}

impl CommitForm {
    /// Opens the box. The page keeps the form, so that it hears about the commit even if the box is
    /// closed before GitHub answers.
    pub fn open(plan: Plan, about: &Editing, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let (login, can_push, protected) = (about.login().to_string(), about.can_push(), about.is_protected());
        let form = cx.new(|cx| Self::new(plan, login, can_push, protected, window, cx));
        let (shown, message) = (form.clone(), form.read(cx).message.clone());
        let title = if can_push { "Commit changes" } else { "Propose changes" };
        window.open_dialog(cx, move |dialog, _, _| dialog.title(title).w(px(560.)).child(shown.clone()));
        // The dialog takes the focus first.
        window.defer(cx, move |window, cx| message.focus_handle(cx).focus(window, cx));
        form
    }

    fn new(
        plan: Plan,
        login: String,
        can_push: bool,
        protected: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let message = cx.new(|cx| InputState::new(window, cx).placeholder(plan.says.clone()));
        let body = cx.new(|cx| TextareaState::new(window, cx).placeholder("Say why, if it isn't obvious").rows(4));
        let name = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe(&message, |_, _, _: &InputEvent, cx| cx.notify()).detach();
        cx.subscribe(&name, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                (this.named, this.error) = (true, None);
                cx.notify();
            }
        })
        .detach();
        cx.subscribe_in(&hub(cx).clone(), window, |this, _, change: &Change, window, cx| match change {
            Change::Outbox(account) if *account == this.plan.account => this.look(window, cx),
            Change::Page(account, key)
                if *account == this.plan.account && (key.contains("/branches?") || *key == wants::my_forks().key()) =>
            {
                this.suggest_name(window, cx);
            }
            _ => {}
        })
        .detach();
        let mut this = Self {
            plan,
            login,
            can_push,
            protected,
            message,
            body,
            direct: can_push && !protected,
            name,
            named: false,
            asked: None,
            error: None,
        };
        let account = this.plan.account;
        let engine = hub(cx).read(cx).engine.clone();
        if !can_push {
            engine.want(account, wants::my_forks(), Priority::Now, 60);
        }
        engine.want(account, lists::branches(&this.plan.repo), Priority::Now, 60);
        this.suggest_name(window, cx);
        this
    }

    /// Where the commit goes if it can't go to the repository itself. The second part is whether that
    /// fork has yet to be made. `None` until GitHub said which forks there are.
    fn fork(&self, cx: &App) -> Option<(String, bool)> {
        hub(cx).read(cx).saved::<MyForks>(self.plan.account, &wants::my_forks())?;
        let name = self.plan.repo.split('/').next_back().unwrap_or_default();
        Some(match my_fork(self.plan.account, &self.plan.repo, cx) {
            Some(fork) => (fork, false),
            None => (format!("{}/{name}", self.login), true),
        })
    }

    fn suggest_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.named || self.asked.is_some() {
            return;
        }
        let mut places = vec![self.plan.repo.clone()];
        if !self.can_push
            && let Some((fork, false)) = self.fork(cx)
        {
            hub(cx).read(cx).engine.want(self.plan.account, lists::branches(&fork), Priority::Now, 60);
            places.push(fork);
        }
        let hub = hub(cx).read(cx);
        let lists = places.iter().filter_map(|repo| {
            hub.store.list::<Branch>(self.plan.account, &lists::branches(repo).key()).ok().flatten()
        });
        let taken: Vec<String> = lists.flatten().map(|b| b.name).collect();
        let name = free_branch(&self.login, &taken);
        if self.name.read(cx).value() != name {
            self.name.update(cx, |input, cx| input.set_value(name, window, cx));
        }
        cx.notify();
    }

    /// Workflow files need a permission that Oxel didn't ask for at first.
    fn needs_sign_in(&self, cx: &App) -> bool {
        let workflows = |path: &str| path.starts_with(".github/workflows/");
        let touched = self.plan.files.iter().any(|f| workflows(&f.path) || f.was.as_deref().is_some_and(workflows));
        touched && hub(cx).read(cx).engine.has_scope(self.plan.account, "workflow") == Some(false)
    }

    fn is_ready(&self, cx: &App) -> bool {
        let named = self.direct || !self.name.read(cx).value().trim().is_empty();
        let place = self.can_push || self.fork(cx).is_some();
        self.asked.is_none() && named && place && !self.needs_sign_in(cx)
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if !self.is_ready(cx) {
            return;
        }
        let plan = &self.plan;
        let (repo, fork) = match self.fork(cx).filter(|_| !self.can_push) {
            None => (plan.repo.clone(), None),
            Some((fork, false)) => (fork, None),
            Some((fork, true)) => {
                let name = fork.split('/').next_back().unwrap_or_default().to_string();
                let (from, owner) = (plan.repo.clone(), self.login.clone());
                (fork, Some(NewFork { from, owner, org: false, name, default_branch_only: true }))
            }
        };
        let typed = self.message.read(cx).value().trim().to_string();
        let new_branch = (!self.direct).then(|| self.name.read(cx).value().trim().replace(' ', "-"));
        let landed = Landed {
            repo: repo.clone(),
            branch: new_branch.clone().unwrap_or_else(|| plan.branch.clone()),
            suggested: new_branch.is_some(),
        };
        let commit = Commit {
            repo,
            branch: plan.branch.clone(),
            base: plan.base.clone(),
            message: if typed.is_empty() { plan.says.clone() } else { typed },
            body: self.body.read(cx).value().trim().to_string(),
            files: plan.files.clone(),
            new_branch,
            fork,
        };
        match hub(cx).read(cx).engine.create(plan.account, Action::Commit(Box::new(commit))) {
            Ok(id) => (self.asked, self.error) = (Some((id, landed)), None),
            Err(e) => self.error = Some(e.to_string()),
        }
        cx.notify();
    }

    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, _)) = self.asked else { return };
        match outcome(self.plan.account, id, cx) {
            None => return,
            Some(Ok(_)) => {
                let Some((_, landed)) = self.asked.take() else { return };
                window.close_dialog(cx);
                cx.emit(CommitEvent::Done(landed));
            }
            // A sentence starts with a capital letter.
            Some(Err(why)) if why.to_lowercase().starts_with(MOVED_ON) => {
                self.asked = None;
                window.close_dialog(cx);
                cx.emit(CommitEvent::MovedOn);
            }
            Some(Err(why)) => (self.asked, self.error) = (None, Some(why)),
        }
        cx.notify();
    }

    fn places(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let code = |text: &str| {
            let text = SharedString::from(text.to_string());
            div().min_w_0().truncate().font_family(cx.look().code_font.clone()).child(text)
        };
        let name = Input::new(&self.name).prefix(octicon(Octicon::GitBranch, p.fg_muted));
        if !self.can_push {
            let to = match self.fork(cx) {
                Some((fork, true)) => format!("Oxel makes the fork {fork} for it, which takes a moment."),
                Some((fork, false)) => format!("It goes to your fork, {fork}."),
                None => "Looking for your fork…".into(),
            };
            let about = format!("You can't commit to {} itself. {to}", self.plan.repo);
            let failed = hub(cx).read(cx).engine.page_state(self.plan.account, &wants::my_forks().key()).error;
            if let Some(why) = failed.filter(|_| self.fork(cx).is_none()) {
                let text = format!("Oxel couldn't ask GitHub for your forks: {}.", refused::why(&why));
                let account = self.plan.account;
                let again = Button::new("ask-for-forks").label("Try again").on_click(move |_, _, cx| {
                    hub(cx).read(cx).engine.want(account, wants::my_forks(), Priority::Now, 0);
                });
                return vstack(8.).child(trouble(text, cx)).child(again);
            }
            return vstack(6.)
                .child(field_label("Branch in your fork", true, cx))
                .child(name)
                .child(small_note(about, cx));
        }
        let choice = |id: &'static str, icon, words: Div, says: String, direct: bool| {
            let radio = Radio::new(id).accessibility_label(says).checked(self.direct == direct);
            let pick = |this: &mut Self, direct, cx: &mut Context<Self>| {
                this.direct = direct;
                cx.notify();
            };
            hstack(8.)
                .id(SharedString::from(format!("{id}-row")))
                .min_h(px(28.))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| pick(this, direct, cx)))
                .child(radio.on_change(cx.listener(move |this, _, _, cx| pick(this, direct, cx))))
                .child(octicon(icon, p.fg_muted))
                .child(words)
        };
        let to =
            hstack(4.).min_w_0().child("Commit to").child(code(&self.plan.branch).font_weight(FontWeight::SEMIBOLD));
        let to = choice("direct", Octicon::GitCommit, to, format!("Commit to {}", self.plan.branch), true);
        let new = "Make a new branch for this commit and open a pull request";
        let new = choice("branch", Octicon::GitPullRequest, div().child(new), new.into(), false);
        let warning = (self.protected && self.direct).then(|| {
            let text = format!("{} is protected. GitHub may refuse a commit without a pull request.", self.plan.branch);
            small_note(text, cx).text_color(color(p.fg_attention))
        });
        vstack(4.).child(to).child(new).children(warning).when(!self.direct, |d| d.child(div().pl(px(24.)).child(name)))
    }
}

impl Render for CommitForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.asked.is_some();
        let ready = self.is_ready(cx);
        let label = if self.direct { "Commit changes" } else { "Propose changes" };
        let send = Button::new("send-commit").primary().label(label).loading(busy).disabled(!ready);
        let many = self.plan.files.len();
        let sign_in = self.needs_sign_in(cx).then(|| {
            let text = "Files in .github/workflows need a permission that you haven't given Oxel yet. Sign in again to \
                        give it. Your changes are kept.";
            vstack(8.).child(trouble(text, cx)).child(Button::new("sign-in-again").label("Sign in again").on_click(
                |_, window, cx| {
                    // The sign-in shows in place of the page, below this box.
                    window.close_dialog(cx);
                    window.dispatch_action(Box::new(SignInAgain::default()), cx);
                },
            ))
        });
        let waiting = busy.then(|| match self.asked.as_ref().is_some_and(|(_, l)| l.repo != self.plan.repo) {
            true => "Working on it. GitHub may take a minute to copy the repository.",
            false => "Working on it…",
        });
        vstack(16.)
            .key_context("CommitBox")
            .on_action(cx.listener(|this, _: &Send, _, cx| this.submit(cx)))
            .py(px(8.))
            .child(vstack(6.).child(field_label("Commit message", false, cx)).child(Input::new(&self.message)))
            .child(vstack(6.).child(field_label("Longer description", false, cx)).child(Textarea::new(&self.body)))
            .when(many > 1, |d| d.child(strong(format!("{many} files change"))))
            .child(self.places(cx))
            .children(sign_in)
            .children(self.error.clone().map(|e| trouble(e, cx)))
            .child(
                hstack(8.).child(div().flex_1().min_w_0().children(waiting.map(|text| small_note(text, cx)))).child(
                    hstack(8.)
                        .flex_none()
                        .child(Button::new("cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
                        .child(send.on_click(cx.listener(|this, _, _, cx| this.submit(cx)))),
                ),
            )
    }
}
