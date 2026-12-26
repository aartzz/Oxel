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
        assert!(apply_with(&Settings::default(), false, cx).is_empty());
        let mut expected = ORIGINAL.trim().lines().map(str::to_owned).collect::<Vec<_>>();
        if !cfg!(target_os = "macos") {
            for line in &mut expected {
                if line.contains("::Paste") {
                    *line = line.replacen("cmd-", "ctrl-", 1);
                }
            }
        }
        expected.splice(30..30, NEW.trim().lines().map(str::to_owned));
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
        apply_with(&Settings::default(), true, cx);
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
        settings.keys.insert("cmd-r".into(), String::new());
        settings.keys.insert("cmd-0".into(), "code::Refresh".into());
        assert_eq!(apply(&settings, cx), Vec::<String>::new());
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
        apply(&Settings::default(), cx);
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
        apply(&Settings::default(), cx);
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
