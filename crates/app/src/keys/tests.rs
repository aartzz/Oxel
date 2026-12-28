const ORIGINAL: &str = "
cmd-q oxel::Quit -
cmd-h oxel::Hide -
alt-cmd-h oxel::HideOthers -
cmd-m oxel::Minimize -
cmd-t oxel::NewTab -
cmd-w oxel::CloseTab -
cmd-shift-w oxel::CloseWindow -
ctrl-tab oxel::NextRecentTab -
cmd-shift-] oxel::NextTab -
ctrl-shift-tab oxel::PreviousRecentTab -
cmd-shift-[ oxel::PreviousTab -
cmd-[ oxel::Back -
cmd-] oxel::Forward -
cmd-shift-t oxel::ReopenTab -
cmd-shift-i oxel::GoToInbox -
cmd-shift-h oxel::GoHome -
cmd-shift-c oxel::CopyLink -
cmd-shift-o oxel::OpenInBrowser -
cmd-, oxel::OpenSettings -
cmd-k oxel::TogglePalette -
cmd-shift-p oxel::TogglePalette -
cmd-1 oxel::ShowTab -
cmd-2 oxel::ShowTab -
cmd-3 oxel::ShowTab -
cmd-4 oxel::ShowTab -
cmd-5 oxel::ShowTab -
cmd-6 oxel::ShowTab -
cmd-7 oxel::ShowTab -
cmd-8 oxel::ShowTab -
cmd-9 oxel::ShowTab -
cmd-r issue_document::Refresh IssueDocument
shift-e focus::Done Oxel && !Input
shift-h focus::Snooze Oxel && !Input
shift-n focus::Next Oxel && !Input
j inbox::Next InboxList
down inbox::Next InboxList
k inbox::Previous InboxList
up inbox::Previous InboxList
enter inbox::OpenThread InboxList
o inbox::OpenThread InboxList
e inbox::Done InboxList
shift-i inbox::MarkRead InboxList
s inbox::Save InboxList
shift-m inbox::Unsubscribe InboxList
m inbox::Mute InboxList
f inbox::Focus InboxList
h inbox::Snooze InboxList
z inbox::UndoSnooze InboxList
x inbox::Check InboxList
cmd-a inbox::CheckAll InboxList
/ inbox::Search InboxList
cmd-f inbox::Search Inbox
cmd-r inbox::Refresh Inbox
cmd-r thread::Refresh Thread
] thread::NextTab Thread && !Input
[ thread::PreviousTab Thread && !Input
r thread::Comment Thread && !Input
j thread::NextFile Thread && !Input
k thread::PreviousFile Thread && !Input
v thread::ToggleViewed Thread && !Input
n thread::NextConversation Thread && !Input
p thread::PreviousConversation Thread && !Input
l thread::PickLabels Thread && !Input
a thread::PickAssignees Thread && !Input
m thread::PickMilestone Thread && !Input
q thread::PickReviewers Thread && !Input
shift-o thread::CheckoutPull Thread && !Input
cmd-enter thread::Send Thread
escape thread::Leave Thread > Input
j search::Next Search && !Input
down search::Next Search && !Input
k search::Previous Search && !Input
up search::Previous Search && !Input
enter search::Open Search && !Input
o search::Open Search && !Input
cmd-enter search::OpenBackground Search && !Input
/ search::FocusSearch Search && !Input
cmd-f search::FocusSearch Filterable
cmd-r search::Refresh Search
escape search::FocusList Search > Input
x many::Toggle Search && !Input
shift-x many::RangeTo Search && !Input
cmd-a many::AllRows Search && !Input
escape many::ClearRows Choosing && !Input
enter many::Confirm Confirming
space peek::TogglePeek Search && !Input
escape peek::ClosePeek Search && !Input
pagedown peek::PeekDown Search && !Input
pageup peek::PeekUp Search && !Input
space peek::TogglePeek InboxList
escape peek::ClosePeek InboxList
pagedown peek::PeekDown InboxList
pageup peek::PeekUp InboxList
cmd-enter code::SendComment Code
cmd-enter code::SendComment Discussion
j code::Next Code && !Input
down code::Next Code && !Input
k code::Previous Code && !Input
up code::Previous Code && !Input
enter code::Open Code && !Input
t code::GoToFile Code && !Input
y code::CopyPermalink Code && !Input
b code::OpenBlame Code && !Input
l code::JumpToLine Code && !Input
e code::EditThis Code && !Input
cmd-r code::Refresh Code
escape code::Leave Code > Input
escape code::Leave Code
j actions::Next Actions && !Input
down actions::Next Actions && !Input
k actions::Previous Actions && !Input
up actions::Previous Actions && !Input
enter actions::OpenRun Actions && !Input
cmd-r actions::Refresh Actions
escape actions::Leave Actions > Input
escape actions::Leave Actions
j agents::Next Agents && !Input
down agents::Next Agents && !Input
k agents::Previous Agents && !Input
up agents::Previous Agents && !Input
enter agents::OpenTask Agents && !Input
cmd-enter agents::Start Agents
cmd-r agents::Refresh Agents
escape agents::Leave Agents > Input
escape agents::Leave Agents
cmd-b editor::Bold MarkdownEditor > Input
cmd-i editor::Italic MarkdownEditor > Input
cmd-e editor::Code MarkdownEditor > Input
cmd-k editor::Link MarkdownEditor > Input
cmd-shift-. editor::Quote MarkdownEditor > Input
cmd-shift-e editor::Outside MarkdownEditor > Input
enter editor::GoOn MarkdownEditor > Input
escape editor::CloseMenu MarkdownEditor > Input
tab editor::LevelIn MarkdownEditor > Input
shift-tab editor::LevelOut MarkdownEditor > Input
cmd-shift-v editor::PastePlain MarkdownEditor > Input
cmd-enter create::Submit CreatePage
cmd-r milestones_page::Refresh Milestones
cmd-r labels_page::Refresh Labels
1 local::Tab1 Local && !Input
2 local::Tab2 Local && !Input
3 local::Tab3 Local && !Input
4 local::Tab4 Local && !Input
5 local::Tab5 Local && !Input
j local::MoveNext Local && !Input
down local::MoveNext Local && !Input
k local::MovePrev Local && !Input
up local::MovePrev Local && !Input
space local::ToggleStage Local && !Input
enter local::OpenSelected Local && !Input
backspace local::DiscardSelected Local && !Input
c local::FocusMessage Local && !Input
alt-up local::RebaseUp Local && !Input
alt-down local::RebaseDown Local && !Input
p local::RebasePick Local && !Input
r local::RebaseReword Local && !Input
s local::RebaseSquash Local && !Input
f local::RebaseFixup Local && !Input
d local::RebaseDrop Local && !Input
cmd-v local::PastePatch Local && !Input
cmd-enter local::CommitNow Local
cmd-r local::RefreshRepo Local
escape local::EscapeLocal Local
cmd-r profile::Refresh Profile
cmd-f profile::Filter Profile
escape profile::Leave Profile > Input
down project::Next Project && !Input && !DraftPanel && !Picker
j project::Next Project && !Input && !DraftPanel && !Picker
up project::Previous Project && !Input && !DraftPanel && !Picker
k project::Previous Project && !Input && !DraftPanel && !Picker
left project::Left Project && !Input && !DraftPanel && !Picker
h project::Left Project && !Input && !DraftPanel && !Picker
right project::Right Project && !Input && !DraftPanel && !Picker
l project::Right Project && !Input && !DraftPanel && !Picker
enter project::Open Project && !Input && !DraftPanel && !Picker
cmd-enter project::OpenBackground Project && !Input && !DraftPanel && !Picker
backspace project::ClearCell Project && !Input && !DraftPanel && !Picker
delete project::ClearCell Project && !Input && !DraftPanel && !Picker
n project::AddItem Project && !Input && !DraftPanel && !Picker
cmd-shift-up project::MoveUp Project && !Input && !DraftPanel && !Picker
cmd-shift-down project::MoveDown Project && !Input && !DraftPanel && !Picker
cmd-shift-left project::MoveLeft Project && !Input && !DraftPanel && !Picker
cmd-shift-right project::MoveRight Project && !Input && !DraftPanel && !Picker
tab project::TabNext CellInput > Input
escape project::CancelEdit CellInput > Input
escape project::CancelEdit AddInput > Input
t project::GoToday Project && !Input && !DraftPanel && !Picker
cmd-f project::FocusFilter Project && !DraftPanel && !Picker
/ project::FocusFilter Project && !Input && !DraftPanel && !Picker
escape project::LeaveFilter ProjectFilter > Input
cmd-r project::Refresh Project
cmd-enter project_draft::SaveDraft DraftPanel
escape project_draft::CloseDraft DraftPanel
escape project_draft::CloseDraft DraftPanel > Input
cmd-r home::Refresh Home
down theme_menu::Next ThemeMenu
ctrl-n theme_menu::Next ThemeMenu
up theme_menu::Previous ThemeMenu
ctrl-p theme_menu::Previous ThemeMenu
enter theme_menu::Choose ThemeMenu
space theme_menu::Choose ThemeMenu
escape theme_menu::Dismiss ThemeMenu
down font_menu::Next FontMenu > Input
ctrl-n font_menu::Next FontMenu > Input
up font_menu::Previous FontMenu > Input
ctrl-p font_menu::Previous FontMenu > Input
escape font_menu::Dismiss FontMenu > Input
escape font_menu::Dismiss FontMenu
cmd-f settings_page::FocusSearch SettingsPage
escape settings_page::ClearSearch SettingsSearch > Input
down picker::Next Picker > Input
ctrl-n picker::Next Picker > Input
up picker::Previous Picker > Input
ctrl-p picker::Previous Picker > Input
escape picker::Dismiss Picker > Input
cmd-enter repos::Submit RepoForm
cmd-s files::CommitChanges ChangeFiles
cmd-enter files::CommitChanges ChangeFiles
cmd-enter files::CommitChanges ChangeFiles > Input
cmd-enter commit_box::Send CommitBox
cmd-enter commit_box::Send CommitBox > Input
home list_navigation::FirstRow GistList && !Input
end list_navigation::LastRow GistList && !Input
j gists::Next Gists && !Input
down gists::Next Gists && !Input
k gists::Previous Gists && !Input
up gists::Previous Gists && !Input
enter gists::OpenGist Gists && !Input
cmd-enter gists::Send Gists
cmd-enter gists::Send GistForm
escape gists::Leave GistForm > Input
cmd-r gists::Refresh Gists
escape gists::Leave Gists > Input
escape gists::Leave Gists
j drafts::Next Drafts && !Input
down drafts::Next Drafts && !Input
k drafts::Previous Drafts && !Input
up drafts::Previous Drafts && !Input
enter drafts::OpenDraft Drafts && !Input
cmd-r drafts::Refresh Drafts
escape drafts::Leave Drafts
escape inbox_rule::Cancel RuleForm
escape inbox_rule::Cancel RuleField > Input
escape menu::Dismiss SideMenu
";

use super::*;
use core::prelude::v1::test;

const NEW: &str = "
cmd-y oxel::OpenHistory -
? oxel::KeyboardShortcuts Oxel && !Input
g c oxel::GoToCode Oxel && !Input
g i oxel::GoToIssues Oxel && !Input
g p oxel::GoToPulls Oxel && !Input
g a oxel::GoToActions Oxel && !Input
g b oxel::GoToProjects Oxel && !Input
g w oxel::GoToWiki Oxel && !Input
g g oxel::GoToDiscussions Oxel && !Input
g n oxel::GoToInbox Oxel && !Input
g d oxel::GoHome Oxel && !Input
";

#[gpui_kit::test]
fn defaults(cx: &mut TestAppContext) {
    cx.update(|cx| {
        assert!(apply_with(&Settings::default(), &BTreeMap::new(), false, cx).is_empty());
        let mut expected = ORIGINAL.trim().lines().map(str::to_owned).collect::<Vec<_>>();
        expected.splice(
            4..4,
            [
                "ctrl-cmd-f oxel::ToggleFullScreen -",
                "cmd-= oxel::TextSizeLarger -",
                "cmd-- oxel::TextSizeSmaller -",
                "cmd-0 oxel::TextSizeReset -",
            ]
            .into_iter()
            .map(str::to_owned),
        );
        expected.splice(34..34, NEW.trim().lines().map(str::to_owned));
        for (module, context) in
            [("inbox", "InboxList"), ("search", "Search && !Input"), ("code", "CodeSearchList && !Input")]
        {
            let at = expected.iter().position(|line| line.starts_with(&format!("j {module}::Next "))).unwrap();
            expected.splice(
                at..at,
                [
                    format!("home list_navigation::FirstRow {context}"),
                    format!("end list_navigation::LastRow {context}"),
                ],
            );
        }
        let after_search =
            expected.iter().position(|line| line == "escape search::FocusList Search > Input").unwrap() + 1;
        expected.splice(
            after_search..after_search,
            [
                "home list_navigation::FirstRow FindAll && !Input",
                "end list_navigation::LastRow FindAll && !Input",
                "j find_all::Next FindAll && !Input",
                "down find_all::Next FindAll && !Input",
                "k find_all::Previous FindAll && !Input",
                "up find_all::Previous FindAll && !Input",
                "enter find_all::Open FindAll && !Input",
                "cmd-enter find_all::OpenBackground FindAll && !Input",
                "/ find_all::FocusSearch FindAll && !Input",
                "cmd-f find_all::FocusSearch FindAll",
                "cmd-r find_all::Refresh FindAll",
                "down find_all::SuggestNext FindAll > Input",
                "up find_all::SuggestPrevious FindAll > Input",
                "tab find_all::SuggestAccept FindAll > Input",
                "escape find_all::FocusList FindAll > Input",
            ]
            .into_iter()
            .map(str::to_owned),
        );
        let after_drafts = expected.iter().position(|line| line == "escape drafts::Leave Drafts").unwrap() + 1;
        expected.splice(
            after_drafts..after_drafts,
            [
                "j history::Next History && !Input",
                "down history::Next History && !Input",
                "k history::Previous History && !Input",
                "up history::Previous History && !Input",
                "enter history::OpenEntry History && !Input",
                "cmd-f history::FocusFilter History",
                "/ history::FocusFilter History && !Input",
                "escape history::Leave History > Input",
            ]
            .into_iter()
            .map(str::to_owned),
        );
        // One find for files, logs, threads and documents took the place of `code::FindInFile` and `actions::Find`.
        let last = expected.iter().position(|line| line == "escape menu::Dismiss SideMenu").unwrap();
        expected.splice(
            last..last,
            [
                "cmd-f find::Open Findable",
                "cmd-g find::Next Findable",
                "cmd-shift-g find::Previous Findable",
                "escape find::Close FindBar",
                "escape find::Close FindBar > Input",
            ]
            .map(str::to_owned),
        );
        if !cfg!(target_os = "macos") {
            for line in &mut expected {
                *line =
                    line.replace("ctrl-cmd-", "ctrl-alt-").replace("alt-cmd-", "ctrl-alt-").replace("cmd-", "ctrl-");
            }
        }
        let mut used = std::collections::HashSet::new();
        for (i, b) in cx.key_bindings().borrow().bindings().skip(cx.global::<KitKeys>().bindings.len()).enumerate() {
            let keys = b.keystrokes().iter().map(|s| s.unparse(OperatingSystem::Mac)).collect::<Vec<_>>().join(" ");
            let context = b.predicate().map_or("-".to_string(), |p| p.to_string());
            assert_eq!(format!("{keys} {} {context}", b.action().name()), expected[i], "binding {i}");
            assert!(used.insert((keys.clone(), context)));
        }
        assert_eq!(used.len(), expected.len());
        for (sequence, _) in &used {
            for (prefix, _) in &used {
                assert!(
                    !sequence.strip_prefix(prefix).is_some_and(|s| s.starts_with(' ')),
                    "{prefix} shadows {sequence}"
                );
            }
        }
    });
}

#[gpui_kit::test]
fn voice_over_keeps_single_keys(cx: &mut TestAppContext) {
    cx.update(|cx| {
        apply_with(&Settings::default(), &BTreeMap::new(), true, cx);
        assert!(
            cx.key_bindings()
                .borrow()
                .bindings()
                .skip(cx.global::<KitKeys>().bindings.len())
                .all(|b| b.keystrokes().len() == 1)
        );
    });
    assert!(table(true).iter().all(|k| k.binding.keystrokes().len() == 1));
    assert_eq!(table(false).len() - table(true).len(), 9);
}

#[gpui_kit::test]
fn sheet_uses_live_bindings(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        let mut settings = Settings::default();
        settings.keys.insert(views::shortcut_rules::for_this_system("cmd-r").into(), String::new());
        settings.keys.insert(views::shortcut_rules::for_this_system("cmd-0").into(), "code::Refresh".into());
        assert_eq!(apply(&settings, &BTreeMap::new(), cx), Vec::<String>::new());
        let contexts = ["Oxel", "Code"].map(|s| KeyContext::parse(s).unwrap());
        let [page, all] = rows(&contexts, true, cx);
        assert!(page.iter().any(|(name, _)| name == "Go to file"));
        assert!(page.iter().any(|(name, b)| name == "Refresh" && b.keystrokes()[0].key() == "0"));
        assert!(!page.iter().any(|(name, b)| name == "Refresh" && b.keystrokes()[0].key() == "r"));
        assert!(all.iter().any(|(name, _)| name == "Keyboard shortcuts"));
        assert_eq!(action_name("local::StageLine"), "Stage line");
    });
}

#[gpui_kit::test]
fn sequences_leave_input_alone(cx: &mut TestAppContext) {
    struct Field(Entity<ui::InputState>);
    impl Render for Field {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().key_context("Oxel").child(ui::Input::new(&self.0))
        }
    }
    cx.update(|cx| {
        gpui_kit::init(cx);
        apply(&Settings::default(), &BTreeMap::new(), cx);
    });
    let window = cx.add_window(|window, cx| {
        let input = cx.new(|cx| ui::InputState::new(window, cx));
        input.update(cx, |input, cx| input.focus(window, cx));
        Field(input)
    });
    cx.run_until_parked();
    cx.simulate_keystrokes(window.into(), "g i");
    window.update(cx, |field, _, cx| assert_eq!(field.0.read(cx).value().as_str(), "gi")).unwrap();
}

#[gpui_kit::test]
fn question_mark_and_escape(cx: &mut TestAppContext) {
    use ui::WindowExt;
    struct Page(FocusHandle);
    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .key_context("Oxel")
                .track_focus(&self.0)
                .on_action(|_: &KeyboardShortcuts, window, cx| show(true, window, cx))
                .child(div().key_context("Code"))
        }
    }
    let opening = cx.update(|cx| {
        gpui_kit::init(cx);
        ui::theme::apply(ui::Look::default(), WindowAppearance::Light, cx);
        apply(&Settings::default(), &BTreeMap::new(), cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                Page(focus)
            })
        })
    });
    let (window, _) = cx.foreground_executor().block_test(opening).unwrap();
    cx.run_until_parked();
    for width in [800., 1240.] {
        cx.simulate_window_resize(window, size(px(width), px(700.)));
        cx.run_until_parked();
        for (key, open) in [("?", true), ("escape", false)] {
            cx.simulate_keystrokes(window, key);
            window.update(cx, |_, window, cx| assert_eq!(window.has_active_dialog(cx), open)).unwrap();
        }
    }
}

#[gpui_kit::test]
fn old_settings_files_add_keys_without_dropping_defaults_and_empty_unbinds_everywhere(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        let mut settings = Settings::default();
        settings.keys.insert("cmd-j".into(), "inbox::Done".into());
        settings.keys.insert("j".into(), String::new());
        assert_eq!(apply(&settings, &BTreeMap::new(), cx), Vec::<String>::new());

        let inbox = ["Oxel", "Inbox", "InboxList"].map(|s| KeyContext::parse(s).unwrap());
        let map = cx.key_bindings();
        let map = map.borrow();

        // Adding cmd-j for inbox::Done keeps its default `e` working too.
        let e_stroke = [Keystroke::parse_with_os("e", OperatingSystem::Mac).unwrap()];
        let (e_matches, _) = map.bindings_for_input(&e_stroke, &inbox);
        assert!(e_matches.iter().any(|b| b.action().name() == "inbox::Done"), "default e must still work");

        let cmd_j = [Keystroke::parse_with_os("cmd-j", OperatingSystem::Mac).unwrap()];
        let (j_matches, _) = map.bindings_for_input(&cmd_j, &inbox);
        assert!(j_matches.iter().any(|b| b.action().name() == "inbox::Done"), "added cmd-j must work");

        // `"j" = ""` unbinds j everywhere (including InboxList and Thread).
        let j_stroke = [Keystroke::parse_with_os("j", OperatingSystem::Mac).unwrap()];
        let (inbox_j, _) = map.bindings_for_input(&j_stroke, &inbox);
        assert!(inbox_j.is_empty(), "j should be unbound in InboxList");
        let thread = ["Oxel", "Thread"].map(|s| KeyContext::parse(s).unwrap());
        let (thread_j, _) = map.bindings_for_input(&j_stroke, &thread);
        assert!(thread_j.is_empty(), "j should be unbound in Thread");
    });
}

#[gpui_kit::test]
fn displaced_deeper_context_action_stops_firing_and_multi_context_action_binds_everywhere(cx: &mut TestAppContext) {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    struct ThreadBox {
        focus: FocusHandle,
        new_tab_hits: Arc<AtomicUsize>,
    }
    impl Render for ThreadBox {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let hits = self.new_tab_hits.clone();
            div()
                .key_context("Oxel")
                .on_action(move |_: &NewTab, _, _| {
                    hits.fetch_add(1, Ordering::SeqCst);
                })
                .child(div().key_context("Thread").track_focus(&self.focus))
        }
    }

    let hits = Arc::new(AtomicUsize::new(0));
    let mut lines = BTreeMap::new();
    lines.insert(views::shortcut_rules::for_this_system("cmd-r").into(), 5);
    lines.insert(views::shortcut_rules::for_this_system("cmd-0").into(), 6);
    lines.insert(views::shortcut_rules::for_this_system("cmd-9").into(), 7);

    // 1. Bind `cmd-r` to global `oxel::NewTab` WITHOUT displacing deeper `thread::Refresh`.
    cx.update(|cx| {
        gpui_kit::init(cx);
        let mut settings = Settings::default();
        settings.keys.insert(views::shortcut_rules::for_this_system("cmd-r").into(), "oxel::NewTab".into());
        assert!(apply(&settings, &lines, cx).is_empty());
    });
    let win = cx.add_window(|window, cx| {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        ThreadBox { focus, new_tab_hits: hits.clone() }
    });
    cx.run_until_parked();

    // 2. Now displace deeper `thread::Refresh` via `-thread::Refresh`, add multi-context `code::SendComment`,
    //    and include an unknown `-oxel::NoSuchAction` on line 7.
    cx.update(|cx| {
        let mut settings = Settings::default();
        settings
            .keys
            .insert(views::shortcut_rules::for_this_system("cmd-r").into(), "oxel::NewTab -thread::Refresh".into());
        settings.keys.insert(views::shortcut_rules::for_this_system("cmd-0").into(), "code::SendComment".into());
        settings.keys.insert(views::shortcut_rules::for_this_system("cmd-9").into(), "-oxel::NoSuchAction".into());
        let problems = apply(&settings, &lines, cx);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].starts_with("Line 7:"), "{problems:?}");

        // Deeper `thread::Refresh` must be completely absent from `Oxel > Thread` bindings for `cmd-r`.
        let cmd_r =
            [Keystroke::parse_with_os(views::shortcut_rules::for_this_system("cmd-r"), OperatingSystem::Mac).unwrap()];
        let thread_ctx = ["Oxel", "Thread"].map(|s| KeyContext::parse(s).unwrap());
        let (r_matches, _) = cx.key_bindings().borrow().bindings_for_input(&cmd_r, &thread_ctx);
        assert!(
            !r_matches.iter().any(|b| b.action().name() == "thread::Refresh"),
            "displaced deeper action should not remain bound"
        );

        // `code::SendComment` has defaults in both `Code` and `Discussion`: `cmd-0` must bind in BOTH.
        let cmd_0 =
            [Keystroke::parse_with_os(views::shortcut_rules::for_this_system("cmd-0"), OperatingSystem::Mac).unwrap()];
        let map = cx.key_bindings();
        let map = map.borrow();
        for ctx_name in ["Code", "Discussion"] {
            let ctx = ["Oxel", ctx_name].map(|s| KeyContext::parse(s).unwrap());
            let (matches, _) = map.bindings_for_input(&cmd_0, &ctx);
            assert!(matches.iter().any(|b| b.action().name() == "code::SendComment"), "missing in {ctx_name}");
        }
    });

    // Dispatch `cmd-r` in the window with focus inside `Oxel > Thread`: `NewTab` fires.
    cx.simulate_keystrokes(win.into(), "secondary-r");
    cx.run_until_parked();
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

/// Linux and Windows have Ctrl where a Mac has Command, and Ctrl is taken more often. This runs on a Mac too.
#[test]
fn ctrl_instead_of_command_takes_no_other_shortcut() {
    let mut all = table(false);
    all.extend(views::keys::table());
    all.extend(views::keys::fixed());
    all.extend(menu_keys());
    let there: Vec<String> = all.iter().map(|k| views::shortcut_rules::with_ctrl(k.keys)).collect();
    let mut clashes = vec![];
    for (i, a) in all.iter().enumerate() {
        for (b, j) in all[..i].iter().zip(0..) {
            let here = a.context.is_none() || b.context.is_none() || a.context == b.context;
            if here && there[i] == there[j] && a.keys != b.keys && !a.binding.action().partial_eq(b.binding.action()) {
                clashes.push(format!("{}: {} ({}) and {} ({})", there[i], a.name, a.keys, b.name, b.keys));
            }
        }
    }
    assert!(clashes.is_empty(), "{clashes:#?}");
}

fn find_menu<'a>(menus: &'a [OwnedMenu], name: &str) -> &'a OwnedMenu {
    menus.iter().find(|m| m.name.as_ref() == name).unwrap_or_else(|| panic!("missing menu {name}"))
}

fn find_submenu<'a>(menu: &'a OwnedMenu, name: &str) -> &'a OwnedMenu {
    menu.items
        .iter()
        .find_map(|item| match item {
            OwnedMenuItem::Submenu(sub) if sub.name.as_ref() == name => Some(sub),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing submenu {name} in {}", menu.name))
}

fn item_checked(menu: &OwnedMenu, name: &str) -> bool {
    menu.items
        .iter()
        .find_map(|item| match item {
            OwnedMenuItem::Action { name: n, checked, .. } if n == name => Some(*checked),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing item {name} in {}", menu.name))
}

fn has_item(menu: &OwnedMenu, name: &str) -> bool {
    menu.items.iter().any(|item| match item {
        OwnedMenuItem::Action { name: n, .. } => n == name,
        OwnedMenuItem::Submenu(sub) => sub.name.as_ref() == name,
        OwnedMenuItem::SystemMenu(os) => os.name.as_ref() == name,
        OwnedMenuItem::Separator => false,
    })
}

#[test]
fn text_size_stepping_clamps_within_bounds() {
    assert_eq!(step_font_sizes(14., 12., 1.), (15., 13.));
    assert_eq!(step_font_sizes(14., 12., -1.), (13., 11.));
    assert_eq!(step_font_sizes(24., 24., 1.), (24., 24.));
    assert_eq!(step_font_sizes(10., 9., -1.), (10., 9.));
}

#[gpui_kit::test]
fn menu_bar_follows_macos_structure_and_reflects_live_state(cx: &mut TestAppContext) {
    use std::sync::Arc;

    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(store::Store::open(&dir.path().join("oxel.db")).unwrap());
    for (id, login) in [(1u64, "mona"), (2u64, "octo")] {
        let user = serde_json::json!({ "id": id, "login": login, "avatar_url": "" });
        store.save_account(&serde_json::from_value(user).unwrap()).unwrap();
    }
    let settings_path = dir.path().join("settings.toml");
    std::fs::write(
        &settings_path,
        "density = \"compact\"\n[theme]\nmode = \"dark\"\n[diff]\nview = \"split\"\nhide_whitespace = true\n",
    )
    .unwrap();
    let mut config = sync::Config::new(dir.path().into());
    (config.web, config.api) = ("http://127.0.0.1:1".into(), "http://127.0.0.1:1".into());
    config.gh = Some("/nowhere/gh".into());
    let vault = Arc::new(github::vault::MemoryVault::default());
    let engine = Arc::new(sync::Engine::start(store.clone(), vault, config));

    cx.update(|cx| {
        gpui_kit::init(cx);
        let shared = views::Hub::install(store, engine, settings::SettingsFile::open(settings_path), cx);
        shared.update(cx, |h, _| h.scope = Some(2));
        apply(&Settings::default(), &BTreeMap::new(), cx);
        set_menus(cx);

        let menus = cx.get_menus().expect("menus installed");
        let names: Vec<&str> = menus.iter().map(|m| m.name.as_ref()).collect();
        assert_eq!(names, ["Oxel", "File", "Edit", "View", "Go", "Window", "Help"]);

        // App menu starts with About Oxel followed by a separator (macOS HIG).
        let app = find_menu(&menus, "Oxel");
        assert!(matches!(&app.items[0], OwnedMenuItem::Action { name, .. } if name == "About Oxel"));
        assert!(matches!(&app.items[1], OwnedMenuItem::Separator));
        assert!(has_item(app, "Check for Updates…"));
        assert!(has_item(app, "Show All"));

        // Account submenu reflects multi-account scope.
        let account = find_submenu(app, "Account");
        assert!(!item_checked(account, "All Accounts"));
        assert!(!item_checked(account, "mona"));
        assert!(item_checked(account, "octo"));

        // File, Edit, Go, Window, Help menus contain extended items.
        let file = find_menu(&menus, "File");
        for label in ["Duplicate Tab", "New Issue…", "New Pull Request…", "Close Other Tabs", "Close Tabs to the Right"]
        {
            assert!(has_item(file, label), "File missing {label}");
        }
        let edit = find_menu(&menus, "Edit");
        assert!(has_item(edit, "Paste as Plain Text"));
        let find = find_submenu(edit, "Find");
        for label in ["Find…", "Find Next", "Find Previous", "Search GitHub…", "Search Code…"] {
            assert!(has_item(find, label), "Edit > Find missing {label}");
        }
        let formatting = find_submenu(edit, "Formatting");
        for label in ["Bold", "Italic", "Inline Code", "Link", "Quote", "Edit in External Editor"] {
            assert!(has_item(formatting, label), "Edit > Formatting missing {label}");
        }

        // View menu reflects settings checkmarks and fullscreen state.
        let view = find_menu(&menus, "View");
        assert!(has_item(view, "Reload Page"));
        assert!(has_item(view, "Enter Full Screen"));
        assert!(!has_item(view, "Exit Full Screen"));
        let appearance = find_submenu(view, "Appearance");
        assert!(!item_checked(appearance, "System"));
        assert!(!item_checked(appearance, "Light"));
        assert!(item_checked(appearance, "Dark"));
        let density = find_submenu(view, "Density");
        assert!(!item_checked(density, "Comfortable"));
        assert!(item_checked(density, "Compact"));
        let diff = find_submenu(view, "Diff Layout");
        assert!(!item_checked(diff, "Unified"));
        assert!(item_checked(diff, "Split"));
        assert!(item_checked(diff, "Hide Whitespace"));

        // Switching fullscreen flips Enter Full Screen -> Exit Full Screen.
        set_fullscreen(true, cx);
        let menus_fs = cx.get_menus().expect("menus updated");
        let view_fs = find_menu(&menus_fs, "View");
        assert!(has_item(view_fs, "Exit Full Screen"));
        assert!(!has_item(view_fs, "Enter Full Screen"));

        // Go menu has Repository and More submenus.
        let go = find_menu(&menus, "Go");
        assert!(has_item(go, "Next Review"));
        assert!(has_item(go, "Pull Requests"));
        assert!(has_item(go, "Local Repositories"));
        let repo = find_submenu(go, "Repository");
        for label in ["Code", "Issues", "Pull Requests", "Actions", "Releases", "Security", "Insights"] {
            assert!(has_item(repo, label), "Go > Repository missing {label}");
        }

        // Window and Help menus follow macOS conventions.
        let window_menu = find_menu(&menus, "Window");
        assert!(has_item(window_menu, "Minimize"));
        assert!(has_item(window_menu, "Zoom"));
        assert!(has_item(window_menu, "Show Previous Tab"));
        assert!(has_item(window_menu, "Show Next Tab"));
        assert!(has_item(window_menu, "Bring All to Front"));

        let help = find_menu(&menus, "Help");
        for label in ["Oxel Help", "Welcome to Oxel", "Keyboard Shortcuts", "Diagnostics", "Libraries in Oxel"] {
            assert!(has_item(help, label), "Help missing {label}");
        }
    });
}
