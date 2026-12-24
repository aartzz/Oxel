//! Settings, written to the settings file.

mod choices;
mod gh;
mod preview;
mod themes;

use std::path::PathBuf;

use gpui_kit::{prelude::*, *};
use settings::{Density, GroupBy, Mode, PullMode};
use ui::{ActiveLook, Button, Disableable, Input, InputEvent, InputState, Octicon, Switch, color, octicon};

use crate::{
    Page, Route, SettingsChanged,
    bits::{heading, icon_button},
    hub,
    local::util::EDITOR_PRESETS,
    rules,
    updates::{HOME, VERSION},
};
use choices::Choice;
use preview::{Shape, Trying};

pub use themes::bind_keys;

const MODES: &[(&str, &str, Mode)] =
    &[("System", "system", Mode::System), ("Light", "light", Mode::Light), ("Dark", "dark", Mode::Dark)];
const DENSITIES: &[(&str, &str, Density)] =
    &[("Comfortable", "comfortable", Density::Comfortable), ("Compact", "compact", Density::Compact)];
const GROUPS: &[(&str, &str, GroupBy)] = &[
    ("Date", "date", GroupBy::Date),
    ("Repository", "repository", GroupBy::Repository),
    ("None", "none", GroupBy::None),
];
const PULLS: &[(&str, &str, PullMode)] = &[
    ("Merge", "merge", PullMode::Merge),
    ("Rebase", "rebase", PullMode::Rebase),
    ("Fast-forward", "ff", PullMode::Ff),
];

const SETTINGS: f32 = 752.;
const PAD: f32 = 24.;
const GAP: f32 = 32.;
/// The settings with the preview next to them.
const PAGE: f32 = SETTINGS + GAP + preview::WIDTH + 2. * PAD;
/// From this width of the window on, the rows keep enough room for that.
const BESIDE: f32 = 1140.;

pub struct SettingsPage {
    editor_input: Entity<InputState>,
    gh_input: Entity<InputState>,
    accent_input: Entity<InputState>,
    /// What was typed there last is not a color.
    accent_wrong: bool,
    /// The menu that is open, and whether it was when the mouse went down on its button.
    open: Option<(Choice, AnyView)>,
    was_open: bool,
    /// What the preview shows in place of the settings.
    trying: Trying,
    /// While the user presses the keys for the shortcut that shows Oxel.
    recording: Option<Subscription>,
    focus: FocusHandle,
}

impl SettingsPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let initial_editor = hub(cx).read(cx).settings.git.editor.clone();
        let editor_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Default app (or e.g. zed {file}:{line})")
                .default_value(initial_editor)
        });
        cx.subscribe_in(&editor_input, window, |this, input, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                let val = input.read(cx).value().trim().to_string();
                let current = hub(cx).read(cx).settings.git.editor.clone();
                if val != current {
                    set(&["git", "editor"], val, cx);
                }
                let _ = this;
            }
        })
        .detach();
        let gh_path = hub(cx).read(cx).settings.gh.path.clone();
        let gh_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("/opt/homebrew/bin/gh").default_value(gh_path));
        cx.subscribe_in(&gh_input, window, |_, input, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                let path = input.read(cx).value().trim().to_string();
                if path != hub(cx).read(cx).settings.gh.path {
                    set(&["gh", "path"], path, cx);
                }
            }
        })
        .detach();
        // It takes a moment to find gh, and to hear who is signed in.
        cx.observe(&hub(cx).clone(), |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(&hub(cx).clone(), window, |this, _, _: &SettingsChanged, window, cx| {
            let editor = hub(cx).read(cx).settings.git.editor.clone();
            if this.editor_input.read(cx).value().as_ref() != editor.as_str() {
                this.editor_input.update(cx, |input, cx| input.set_value(editor, window, cx));
            }
            let gh = hub(cx).read(cx).settings.gh.path.clone();
            if this.gh_input.read(cx).value().as_ref() != gh.as_str() {
                this.gh_input.update(cx, |input, cx| input.set_value(gh, window, cx));
            }
            this.refresh_accent(window, cx);
            this.trying.follow(cx);
            cx.notify();
        })
        .detach();
        choices::ask_repos(cx);
        Self {
            editor_input,
            gh_input,
            accent_input: choices::accent_input(window, cx),
            accent_wrong: false,
            open: None,
            was_open: false,
            trying: Trying::new(cx),
            recording: None,
            focus: cx.focus_handle(),
        }
    }

    fn record(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let focus = self.focus.clone();
        focus.focus(window, cx);
        self.recording = Some(cx.intercept_keystrokes(move |event, window, cx| {
            let keys = &event.keystroke;
            // Somewhere else by now: those keys aren't meant for this.
            let left = !focus.contains_focused(window, cx);
            if !left {
                cx.stop_propagation();
            }
            let held = keys.modifiers.control || keys.modifiers.alt || keys.modifiers.platform;
            let stop = left || keys.key == "escape";
            if stop || held {
                let keys = keys.unparse(OperatingSystem::Mac);
                // Not from inside the interceptor that this removes.
                let this = this.clone();
                cx.defer(move |cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.recording = None;
                        cx.notify();
                    });
                    if !stop {
                        set(&["global_shortcut"], keys, cx);
                    }
                });
            }
        }));
        cx.notify();
    }

    fn shortcut_row(&self, shortcut: &str, cx: &mut Context<Self>) -> Div {
        let shown = Keystroke::parse_with_os(shortcut, OperatingSystem::Mac)
            .map_or(shortcut.to_string(), |keys| keys.display(OperatingSystem::Mac).to_string());
        let text = match (self.recording.is_some(), shortcut) {
            (true, _) => "Press the keys…".into(),
            (_, "") => "Record shortcut".into(),
            _ => shown,
        };
        let record = Button::new("record-shortcut").small().label(text).on_click(cx.listener(|this, _, window, cx| {
            match this.recording.take() {
                Some(_) => cx.notify(),
                None => this.record(window, cx),
            }
        }));
        let clear = icon_button("clear-shortcut", Octicon::X, "Remove shortcut", cx.palette())
            .on_click(|_, _, cx| set(&["global_shortcut"], "", cx));
        hstack(16.)
            .child(
                label("Shortcut to show Oxel", "Works in every app. Press it again to hide Oxel.", false, cx).flex_1(),
            )
            .child(hstack(4.).child(record).when(!shortcut.is_empty(), |d| d.child(clear)))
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
}

impl Focusable for SettingsPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for SettingsPage {
    fn title(&self, _: &App) -> SharedString {
        "Settings".into()
    }
    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Gear, cx.palette().fg_muted)
    }
}

fn vstack(gap: f32) -> Div {
    div().flex().flex_col().gap(px(gap))
}

fn hstack(gap: f32) -> Div {
    div().flex().items_center().gap(px(gap))
}

fn card(pad: f32, bg: u32, border: u32, d: Div) -> Div {
    d.p(px(pad)).rounded(px(6.)).border_1().border_color(color(border)).bg(color(bg))
}

fn set(key: &[&str], value: impl Into<settings::Value>, cx: &mut App) {
    hub(cx).clone().update(cx, |hub, cx| hub.set(key, value, cx));
}

fn section(title: &'static str, cx: &App) -> Div {
    let p = cx.palette();
    vstack(16.).child(div().pb(px(8.)).border_b_1().border_color(color(p.border_muted)).child(heading(title)))
}

fn label(title: &'static str, desc: &'static str, disabled: bool, cx: &App) -> Div {
    let p = cx.palette();
    let (fg, muted) = if disabled { (p.fg_disabled, p.fg_disabled) } else { (p.fg_default, p.fg_muted) };
    vstack(2.)
        .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(color(fg)).child(title))
        .child(div().text_color(color(muted)).child(desc))
}

fn row(title: &'static str, desc: &'static str, disabled: bool, control: impl IntoElement, cx: &App) -> Div {
    hstack(16.).justify_between().child(label(title, desc, disabled, cx).flex_1().min_w_0()).child(control)
}

fn toggle_row(
    title: &'static str,
    desc: &'static str,
    key: &'static [&'static str],
    checked: bool,
    disabled: bool,
    cx: &App,
) -> Div {
    let switch =
        Switch::new(title).checked(checked).disabled(disabled).on_click(move |next: &bool, _, cx| set(key, *next, cx));
    row(title, desc, disabled, switch, cx)
}

fn segmented<T: Copy + PartialEq + 'static>(
    key: &'static [&'static str],
    current: T,
    options: &[(&'static str, &'static str, T)],
    cx: &App,
) -> Div {
    let p = cx.palette();
    let id = key[key.len() - 1];
    card(2., p.bg_muted, p.border_default, hstack(2.)).children(options.iter().enumerate().map(
        |(i, &(text, val, item))| {
            let active = current == item;
            div()
                .id((id, i))
                .role(Role::Button)
                .aria_label(text)
                .aria_selected(active)
                .px(px(10.))
                .py(px(4.))
                .rounded(px(4.))
                .cursor_pointer()
                .map(|d| match active {
                    true => d.bg(color(p.bg_default)).text_color(color(p.fg_default)).font_weight(FontWeight::SEMIBOLD),
                    false => d
                        .text_color(color(p.fg_muted))
                        .hover(|s| s.text_color(color(p.fg_default)).bg(color(p.control_transparent_bg_hover))),
                })
                .on_click(move |_, _, cx| set(key, val, cx))
                .child(text)
        },
    ))
}

fn stepper(name: &'static str, key: &'static [&'static str], value: f32, min: i32, max: i32) -> Div {
    let n = value.round() as i32;
    let btn = |idx: usize, icon: Octicon, tip: String, disabled: bool, next: i32| {
        Button::new((name, idx))
            .small()
            .icon(icon)
            .tooltip(tip)
            .disabled(disabled)
            .on_click(move |_, _, cx| set(key, f64::from(next), cx))
    };
    hstack(8.)
        .child(btn(0, Octicon::Dash, format!("Decrease {name}"), n <= min, (n - 1).max(min)))
        .child(div().w(px(36.)).text_center().font_weight(FontWeight::MEDIUM).child(format!("{n} px")))
        .child(btn(1, Octicon::Plus, format!("Increase {name}"), n >= max, (n + 1).min(max)))
}

fn problems_box(problems: &[String], cx: &App) -> Div {
    let p = cx.palette();
    let heading = hstack(8.)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(p.fg_danger))
        .child(octicon(Octicon::Alert, p.fg_danger))
        .child("Some settings were ignored");
    card(12., p.bg_danger_muted, p.border_danger_muted, vstack(6.))
        .child(heading)
        .children(problems.iter().map(|m| div().text_color(color(p.fg_default)).child(m.clone())))
}

fn rules_section(cx: &App) -> Div {
    let p = cx.palette();
    let hub = hub(cx).read(cx);
    let threads = hub.store.inbox(None).unwrap_or_default();
    let rows = hub.settings.rules.iter().enumerate().map(|(i, rule)| {
        let caught = threads.iter().filter(|t| rules::matches(rule, t)).count();
        let what = format!("{} \u{2192} {}", rules::condition(rule), rules::action(&rule.then));
        let name = if rule.name.is_empty() { what.clone() } else { rule.name.clone() };
        let change = move |enabled: Option<bool>, cx: &mut App| {
            crate::hub(cx).clone().update(cx, |hub, cx| hub.change_settings(|file| file.change_rule(i, enabled), cx));
        };
        hstack(12.)
            .py(px(8.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(
                vstack(2.)
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(name))
                    .child(div().truncate().text_color(color(p.fg_muted)).child(what)),
            )
            .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(format!("catches {caught} now")))
            .child(Switch::new(("rule", i)).checked(rule.enabled).on_click(move |on, _, cx| change(Some(*on), cx)))
            .child(
                icon_button(("remove-rule", i), Octicon::Trash, "Remove rule", p)
                    .on_click(move |_, _, cx| change(None, cx)),
            )
    });
    let help = "To make one, search the inbox for what it should catch, then choose Save. Rules only change what you \
                see here, and removing one brings everything back.";
    section("Inbox rules", cx).child(div().text_color(color(p.fg_muted)).child(help)).child(vstack(0.).children(rows))
}

fn settings_file_section(path: PathBuf, cx: &App) -> Div {
    let p = cx.palette();
    let path_box = div()
        .flex_1()
        .min_w_0()
        .truncate()
        .font_family(cx.look().code_font.clone())
        .text_size(px(12.))
        .text_color(color(p.fg_default))
        .child(path.display().to_string());
    let open = Button::new("open-settings-file")
        .small()
        .label("Open settings file")
        .icon(Octicon::LinkExternal)
        .on_click(move |_, _, cx| cx.open_with_system(&path));
    section("Settings file", cx)
        .child(
            div().text_color(color(p.fg_muted)).child(
                "Keyboard shortcuts are edited directly in the settings file. Everything above is saved there too.",
            ),
        )
        .child(card(10., p.bg_muted, p.border_default, hstack(12.)).justify_between().child(path_box).child(open))
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let h = hub(cx).read(cx);
        let (s, problems, path) =
            (h.settings.clone(), h.settings_problems.clone(), h.settings_file.path().to_path_buf());
        let off = !s.alerts.enabled;
        let themes = [self.theme_row(false, &s.theme.light, cx), self.theme_row(true, &s.theme.dark, cx)];
        let accent = [self.accent_row(&s.theme.accent, cx), self.accent_links_row(&s.theme, cx)];
        let tabs = [self.tab_row(Choice::FirstTab, &s.tabs.first, cx), self.tab_row(Choice::NewTab, &s.tabs.new, cx)];
        // Next to the settings where both have room, and there it stays while they scroll.
        let width = f32::from(window.viewport_size().width);
        let beside = width >= BESIDE;
        let shape = if beside { Shape::Tall } else { Shape::Flat };
        let preview = self.preview(&s, shape, cx);
        let (above, aside) = if beside { (None, Some(preview)) } else { (Some(preview), None) };
        let aside = aside.map(|preview| {
            let margin = ((width - PAGE) / 2.).max(0.) + PAD;
            div().absolute().top(px(PAD)).right(px(margin)).w(px(preview::WIDTH)).child(preview)
        });
        let item = |t, d, c: Div| row(t, d, false, c, cx);
        let tog = |t, d, k, on, dis| toggle_row(t, d, k, on, dis, cx);

        let appearance = section("Appearance", cx)
            .children(above)
            .child(item(
                "Theme mode",
                "Match macOS or pick light or dark.",
                segmented(&["theme", "mode"], s.theme.mode, MODES, cx),
            ))
            .children(themes)
            .children(accent)
            .child(item(
                "Density",
                "Adjust spacing in lists and toolbars.",
                segmented(&["density"], s.density, DENSITIES, cx),
            ))
            .child(self.graph_row(&s.theme, cx));

        let text = section("Text", cx)
            .child(item(
                "Interface size",
                "Menus, lists and comments.",
                stepper("interface size", &["font", "size"], s.font.size, 10, 24),
            ))
            .child(item(
                "Code size",
                "Diffs and code blocks.",
                stepper("code size", &["font", "code_size"], s.font.code_size, 9, 24),
            ));

        let inbox = section("Inbox", cx)
            .child(item(
                "Group by",
                "How notifications are grouped.",
                segmented(&["inbox", "group_by"], s.inbox.group_by, GROUPS, cx),
            ))
            .child(tog(
                "Mark as read when opened",
                "Clear the unread dot on open.",
                &["inbox", "mark_read_on_open"],
                s.inbox.mark_read_on_open,
                false,
            ));

        let reviews = section("Reviews", cx).child(tog(
            "Keep line comments in Oxel until I send the review",
            "Otherwise they are saved as a pending review on GitHub, which only you can see.",
            &["reviews", "keep_drafts_local"],
            s.reviews.keep_drafts_local,
            false,
        ));

        let alerts = section("Alerts", cx)
            .child(tog("Enable alerts", "Show macOS notifications.", &["alerts", "enabled"], s.alerts.enabled, false))
            .child(tog(
                "Review requests",
                "When your review is requested.",
                &["alerts", "review_requests"],
                s.alerts.review_requests,
                off,
            ))
            .child(tog(
                "Mentions",
                "When you or your team are mentioned.",
                &["alerts", "mentions"],
                s.alerts.mentions,
                off,
            ))
            .child(tog(
                "Failed checks",
                "When checks fail on your pull requests.",
                &["alerts", "failed_checks"],
                s.alerts.failed_checks,
                off,
            ));

        let newer = hub(cx).read(cx).update();
        let version = match &newer {
            Some(new) => format!("This is Oxel {VERSION}. Version {new} is out."),
            None => format!("This is Oxel {VERSION}."),
        };
        let releases = Button::new("releases").small().label("See releases").on_click(cx.listener(|_, _, _, cx| {
            hub(cx).clone().update(cx, |hub, cx| {
                if let Some(account) = hub.main_account().map(|a| a.id) {
                    hub.open(account, Route::Releases(HOME.into()), false, cx);
                }
            });
        }));
        let updates = section("Updates", cx)
            .child(tog(
                "Check for updates",
                "Look on GitHub once a day for a newer version.",
                &["updates", "check"],
                s.updates.check,
                false,
            ))
            .child(
                hstack(12.)
                    .py(px(8.))
                    .child(div().flex_1().text_color(color(cx.palette().fg_muted)).child(version))
                    .when(newer.is_some(), |d| d.child(releases)),
            );

        let git_section = self.git_section(&s.git, cx);
        let (gh, permissions) = (self.gh_section(&s.gh, cx), self.permissions_section(cx));
        let shortcut = section("Shortcut", cx).child(self.shortcut_row(&s.global_shortcut, cx));

        let page = div().id("settings-scroll").size_full().overflow_y_scroll().child(
            vstack(28.)
                .w_full()
                .max_w(px(if beside { PAGE } else { SETTINGS + 2. * PAD }))
                .mx_auto()
                .p(px(PAD))
                .when(beside, |d| d.pr(px(PAD + preview::WIDTH + GAP)))
                .when(!problems.is_empty(), |d| d.child(problems_box(&problems, cx)))
                .child(appearance)
                .child(section("Tabs", cx).children(tabs))
                .child(text)
                .child(inbox)
                .child(rules_section(cx))
                .child(reviews)
                .child(alerts)
                .children(cfg!(target_os = "macos").then_some(shortcut))
                .child(git_section)
                .child(gh)
                .children(permissions)
                .child(updates)
                .child(
                    section("What opens in the browser", cx).child(crate::leave::settings_section(cx.entity_id(), cx)),
                )
                .child(settings_file_section(path, cx)),
        );
        // The preview lies over the page, so the wheel scrolls the settings from there too.
        div().id("settings-page").track_focus(&self.focus).relative().size_full().child(page).children(aside)
    }
}

impl SettingsPage {
    fn git_section(&self, git: &settings::Git, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let folders = git.folders.clone();
        let folder_rows = folders.iter().enumerate().map(|(i, folder)| {
            let folders_after = folders.clone();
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

        let presets = EDITOR_PRESETS.iter().enumerate().map(|(i, &(name, cmd))| {
            let active = git.editor.trim() == cmd;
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

        let folders_block = vstack(8.)
            .child(
                hstack(12.)
                    .justify_between()
                    .child(
                        label(
                            "Clone folders",
                            "Folders scanned for local repositories. Leave empty to check common code folders.",
                            false,
                            cx,
                        )
                        .flex_1()
                        .min_w_0(),
                    )
                    .child(
                        Button::new("add-git-folder")
                            .small()
                            .icon(Octicon::Plus)
                            .label("Add folder…")
                            .on_click(cx.listener(|this, _, _, cx| this.add_folder(cx))),
                    ),
            )
            .when(!git.folders.is_empty(), |d| d.child(vstack(0.).children(folder_rows)));

        let editor_block = vstack(8.)
            .child(label(
                "Editor",
                "Command used to open files ({file} and {line} are replaced). Leave empty for the default app.",
                false,
                cx,
            ))
            .child(div().flex().flex_wrap().gap(px(6.)).children(presets))
            .child(Input::new(&self.editor_input));

        section("Git", cx).child(folders_block).child(editor_block).child(row(
            "Pull strategy",
            "How Pull updates your current branch.",
            false,
            segmented(&["git", "pull"], git.pull, PULLS, cx),
            cx,
        ))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[gpui_kit::test]
    fn a_theme_is_seen_before_it_is_chosen(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        crate::code::testing::install(dir.path(), cx);
        cx.update(bind_keys);
        let page = cx.add_window(SettingsPage::new);
        let seen = |cx: &mut TestAppContext| {
            let shown = |page: &mut SettingsPage, _: &mut Window, cx: &mut Context<SettingsPage>| {
                let theme = hub(cx).read(cx).settings.theme.clone();
                page.trying.palette(&theme, cx)
            };
            page.update(cx, shown).unwrap()
        };
        let open = |cx: &mut TestAppContext| {
            page.update(cx, |page, window, cx| page.show_choice(Choice::DarkTheme, window, cx)).unwrap();
            cx.run_until_parked();
        };
        let file = dir.path().join("settings.toml");
        assert_eq!(seen(cx).id, "light");

        // Opening the menu for the dark theme shows that one.
        open(cx);
        assert_eq!(seen(cx).id, "dark");
        cx.simulate_keystrokes(page.into(), "down");
        let pointed = seen(cx);
        assert!(pointed.dark && pointed.id != "dark", "{}", pointed.id);
        cx.simulate_keystrokes(page.into(), "escape");
        assert_eq!(seen(cx).id, "light");
        assert!(!file.exists(), "pointing at a theme wrote the settings");

        // The same for an accent, which goes on top of the theme.
        let green = seen(cx).button_primary_bg_rest;
        let point = |over, cx: &mut TestAppContext| {
            page.update(cx, |page, _, cx| page.trying.point_accent(ui::Accent::Purple, over, cx)).unwrap();
        };
        point(true, cx);
        assert_ne!(seen(cx).button_primary_bg_rest, green);
        point(false, cx);
        assert_eq!(seen(cx).button_primary_bg_rest, green);
        assert!(!file.exists());

        // The chosen one stays, and the preview stays dark with it.
        open(cx);
        cx.simulate_keystrokes(page.into(), "down enter");
        assert_eq!(seen(cx).id, pointed.id);
        assert!(std::fs::read_to_string(&file).unwrap().contains(pointed.id));
    }
}
