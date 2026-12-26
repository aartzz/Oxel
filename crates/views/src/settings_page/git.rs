//! Clones on this Mac: where they are, what opens their files, and how they are pulled.

use gpui_kit::{prelude::*, *};
use settings::PullMode;
use ui::{ActiveLook, Button, Input, InputEvent, InputState, Octicon, color};

use super::rows::{group, label, page, segmented, set, setting_row, toggle_row, with_reset};
use crate::{
    SettingsChanged,
    bits::{hstack, icon_button, vstack},
    hub,
    local::util::EDITOR_PRESETS,
};

const PULLS: &[(&str, &str, PullMode)] = &[
    ("Merge", "merge", PullMode::Merge),
    ("Rebase", "rebase", PullMode::Rebase),
    ("Fast-forward", "ff", PullMode::Ff),
];

/// Minutes between two fetches. The file takes any number.
const FETCHES: &[(&str, i64, u32)] = &[("Never", 0, 0), ("10 min", 10, 10), ("30 min", 30, 30), ("1 hour", 60, 60)];

pub struct Git {
    branch_input: Entity<InputState>,
    editor_input: Entity<InputState>,
    message_input: Entity<InputState>,
}

impl Git {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            branch_input: text_setting("initial_branch", "Git default", |s| &s.initial_branch, window, cx),
            editor_input: text_setting("editor", "Default app (or e.g. zed {file}:{line})", |s| &s.editor, window, cx),
            message_input: text_setting("message_command", "None", |s| &s.message_command, window, cx),
        }
    }

    fn add_folder(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some("Choose folder with git clones".into()),
        });
        cx.spawn(async move |_, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            cx.update(|cx| {
                let mut folders = hub(cx).read(cx).settings.git.folders.clone();
                let mut changed = false;
                for path in paths {
                    let s = path.display().to_string();
                    if !folders.contains(&s) {
                        folders.push(s);
                        changed = true;
                    }
                }
                if changed {
                    let val = settings::Value::from_iter(folders.iter().map(String::as_str));
                    set(&["git", "folders"], val, cx);
                }
            });
        })
        .detach();
    }

    fn folders(&self, folders: &[String], cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let rows = folders.iter().enumerate().map(|(i, folder)| {
            let folders_after = folders.to_vec();
            hstack(8.)
                .py(px(6.))
                .border_b_1()
                .border_color(color(p.border_muted))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(cx.look().code_font.clone())
                        .text_size(px(12.))
                        .child(folder.clone()),
                )
                .child(icon_button(("remove-git-folder", i), Octicon::Trash, "Remove folder", p).on_click(
                    move |_, _, cx| {
                        let mut next = folders_after.clone();
                        if i < next.len() {
                            next.remove(i);
                            let val = settings::Value::from_iter(next.iter().map(String::as_str));
                            set(&["git", "folders"], val, cx);
                        }
                    },
                ))
        });
        let rows: Vec<_> = rows.collect();
        let add = Button::new("add-git-folder")
            .small()
            .icon(Octicon::Plus)
            .accessibility_label("Add clone folder")
            .label("Add folder…")
            .on_click(cx.listener(|this, _, _, cx| this.add_folder(cx)));
        with_reset(
            &["git", "folders"],
            vstack(8.)
                .child(super::rows::row(
                    "Clone folders",
                    "Folders scanned for local repositories. Leave empty to check common code folders.",
                    false,
                    add,
                    cx,
                ))
                .when(!rows.is_empty(), |d| d.child(vstack(0.).children(rows))),
            cx,
        )
    }

    fn editor(&self, editor: &str, cx: &App) -> Div {
        let p = cx.palette();
        let presets = EDITOR_PRESETS.iter().enumerate().map(|(i, &(name, cmd))| {
            let active = editor.trim() == cmd;
            div()
                .id(("editor-preset", i))
                .role(Role::Button)
                .aria_label(name)
                .aria_selected(active)
                .px(px(10.))
                .py(px(4.))
                .rounded(px(6.))
                .border_1()
                .border_color(color(if active { p.border_accent_emphasis } else { p.border_default }))
                .bg(color(if active { p.bg_accent_muted } else { p.bg_default }))
                .text_size(px(12.))
                .cursor_pointer()
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                .on_click(move |_, _, cx| set(&["git", "editor"], cmd, cx))
                .child(name)
        });
        with_reset(
            &["git", "editor"],
            vstack(8.)
                .child(label(
                    "Editor",
                    "Command used to open files ({file} and {line} are replaced). Leave empty for the default app.",
                    false,
                    cx,
                ))
                .child(div().flex().flex_wrap().gap(px(6.)).children(presets))
                .child(Input::new(&self.editor_input).aria_label("Editor command")),
            cx,
        )
    }

    pub(super) fn render_setting(&self, file_key: &str, cx: &mut Context<Self>) -> Option<Div> {
        let s = hub(cx).read(cx).settings.git.clone();
        let c = &s.checks;
        Some(match file_key {
            "git.folders" => self.folders(&s.folders, cx),
            "git.editor" => self.editor(&s.editor, cx),
            "git.pull" => setting_row(
                &["git", "pull"],
                "Pull strategy",
                "How Pull updates your current branch.",
                false,
                segmented(&["git", "pull"], s.pull, PULLS, cx),
                cx,
            ),
            "git.initial_branch" => with_reset(
                &["git", "initial_branch"],
                vstack(8.)
                    .child(label(
                        "Initial branch",
                        "For new local repositories, including folders you publish. Leave empty to use Git’s default or main.",
                        false,
                        cx,
                    ))
                    .child(Input::new(&self.branch_input).aria_label("Initial branch")),
                cx,
            ),
            "git.fetch_every" => setting_row(
                &["git", "fetch_every"],
                "Fetch in the background",
                "For clones that are open in a tab. It never asks for a password, leaves your files alone, and stops on battery below 50%.",
                false,
                segmented(&["git", "fetch_every"], s.fetch_every, FETCHES, cx),
                cx,
            ),
            "git.push_after_commit" => toggle_row(
                "Push after each commit",
                "Never with force. The button for a commit then says so, and the other one only commits.",
                &["git", "push_after_commit"],
                s.push_after_commit,
                false,
                cx,
            ),
            "git.message_command" => with_reset(
                &["git", "message_command"],
                vstack(8.)
                    .child(label(
                        "Command that writes a commit message",
                        ui::mac!("Adds “Write a message” to the commit form. A click there runs this command in the clone and gives it \
                         the whole staged diff. If the command sends that somewhere, your code leaves this Mac. What it \
                         prints goes in the message field. Leave empty for none."),
                        false,
                        cx,
                    ))
                    .child(Input::new(&self.message_input).aria_label("Commit message command")),
                cx,
            ),
            "git.checks.conflict_marks" => toggle_row(
                "Conflict marks",
                "Lines such as <<<<<<< that a conflict left.",
                &["git", "checks", "conflict_marks"],
                c.conflict_marks,
                false,
                cx,
            ),
            "git.checks.secrets" => toggle_row(
                "Secrets",
                "Tokens and private keys. What is found is never shown or saved.",
                &["git", "checks", "secrets"],
                c.secrets,
                false,
                cx,
            ),
            "git.checks.secret_files" => toggle_row(
                "Files that usually hold secrets",
                "New ones, such as .env.",
                &["git", "checks", "secret_files"],
                c.secret_files,
                false,
                cx,
            ),
            "git.checks.big_files" => toggle_row(
                "Files over 50 MB",
                "GitHub refuses files over 100 MB.",
                &["git", "checks", "big_files"],
                c.big_files,
                false,
                cx,
            ),
            "git.checks.line_ends" => toggle_row(
                "Line ends that differ from the file",
                "Windows line ends in a file without them, or the other way round.",
                &["git", "checks", "line_ends"],
                c.line_ends,
                false,
                cx,
            ),
            "git.checks.todo" => toggle_row("TODO in new lines", "And FIXME.", &["git", "checks", "todo"], c.todo, false, cx),
            _ => return None,
        })
    }
}

/// A Git text preference, saved when the field loses focus.
fn text_setting(
    key: &'static str,
    placeholder: &'static str,
    of: fn(&settings::Git) -> &String,
    window: &mut Window,
    cx: &mut Context<Git>,
) -> Entity<InputState> {
    let saved = of(&hub(cx).read(cx).settings.git).clone();
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(saved));
    cx.subscribe_in(&input, window, move |_, input, event: &InputEvent, _, cx| {
        if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
            let typed = input.read(cx).value().trim().to_string();
            if typed != *of(&hub(cx).read(cx).settings.git) {
                set(&["git", key], typed, cx);
            }
        }
    })
    .detach();
    let shown = input.clone();
    cx.subscribe_in(&hub(cx).clone(), window, move |_, _, _: &SettingsChanged, window, cx| {
        let saved = of(&hub(cx).read(cx).settings.git).clone();
        if shown.read(cx).value().as_ref() != saved.as_str() {
            shown.update(cx, |input, cx| input.set_value(saved, window, cx));
        }
    })
    .detach();
    input
}

impl Render for Git {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let git_keys = [
            "git.folders",
            "git.editor",
            "git.pull",
            "git.initial_branch",
            "git.fetch_every",
            "git.push_after_commit",
            "git.message_command",
        ];
        let check_keys = [
            "git.checks.conflict_marks",
            "git.checks.secrets",
            "git.checks.secret_files",
            "git.checks.big_files",
            "git.checks.line_ends",
            "git.checks.todo",
        ];
        let git = group("Git", cx).children(git_keys.into_iter().filter_map(|k| self.render_setting(k, cx)));
        let checks = group("Look for this before a commit", cx)
            .children(check_keys.into_iter().filter_map(|k| self.render_setting(k, cx)));
        page("git-settings", [git, checks], cx)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;
    use crate::{Page, Route, route::AppSettings, settings_page::SettingsPage};

    #[gpui_kit::test]
    fn the_initial_branch_is_saved_on_enter(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        crate::code::testing::install(dir.path(), cx);
        let page = cx.add_window(Git::new);
        page.update(cx, |git, window, cx| {
            window.activate_window();
            git.branch_input.update(cx, |input, cx| input.focus(window, cx));
        })
        .unwrap();
        cx.run_until_parked();
        cx.simulate_input(page.into(), "trunk");
        cx.simulate_keystrokes(page.into(), "enter");
        cx.run_until_parked();
        assert_eq!(cx.read(|cx| hub(cx).read(cx).settings.git.initial_branch.clone()), "trunk");
    }

    #[gpui_kit::test]
    fn what_was_typed_is_saved_when_another_section_opens(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        crate::code::testing::install(dir.path(), cx);
        let page = cx.add_window(|window, cx| SettingsPage::new(AppSettings::Git, window, cx));
        let focus = |page: &mut SettingsPage, window: &mut Window, cx: &mut Context<SettingsPage>| {
            let git = page.made[0].1.clone().downcast::<Git>().unwrap();
            let input = git.read(cx).editor_input.clone();
            // Only a window in front says that something lost the keyboard.
            window.activate_window();
            input.update(cx, |input, cx| input.focus(window, cx));
        };
        page.update(cx, focus).unwrap();
        cx.run_until_parked();
        cx.simulate_input(page.into(), "zed");
        let editor = |cx: &TestAppContext| cx.read(|cx| hub(cx).read(cx).settings.git.editor.clone());
        assert_eq!(editor(cx), "", "still typing");

        let to = Route::Settings(AppSettings::Alerts);
        assert!(page.update(cx, |page, window, cx| page.go(&to, window, cx)).unwrap());
        cx.run_until_parked();
        assert_eq!(editor(cx), "zed");
        assert_eq!(page.update(cx, |page, _, _| page.route()).unwrap(), Some(to));
    }
}
