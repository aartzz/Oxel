//! One module per GitHub page. Draws from the store, never from the network.

mod actions;
mod agents;
mod ahead;
mod aim;
mod autolink;
mod bits;
mod branch_rules;
mod code;
mod codespaces;
mod content;
mod create;
mod discussions;
mod document;
mod drafts_page;
mod editor;
mod embed;
mod files;
mod gists;
mod home;
mod hub;
mod inbox;
mod insights;
mod issue_document;
mod milestones;
mod rules_page;
mod watching;
pub use milestones::MilestonesPage;
mod labels;
mod leave;
pub use labels::LabelsPage;
mod export;
mod local;
mod many;
mod nav;
mod seek;
pub use seek::{SeekPage, Sought};
pub mod pace;
mod packages;
mod page;
mod patch;
#[cfg(test)]
mod peek_checks;
mod picker;
mod profile;
mod project;
mod query;
mod refused;
pub mod releases;
mod repo_list;
mod repo_settings;
pub mod repos;
pub mod review_queue;
mod route;
pub mod rules;
mod saved;
pub mod saved_news;
mod search;
mod security;
mod settings_page;
mod shape;
#[cfg(test)]
mod shape_checks;
mod sign_in;
mod similar;
#[cfg(test)]
mod similar_checks;
pub mod terminal;
mod terms;
mod thread;
pub mod updates;
mod wiki;

pub use actions::{
    ActionsPage, ArtifactPage, CachesPage, CompareRunsPage, RunPage, StartersPage, WatchedRun, watch_run, watched_runs,
};
pub use agents::{
    AgentsPage, AutomationPage, AutomationsPage, NewAutomationPage, NewSpacePage, SpacePage, SpacesPage, TaskPage,
};
pub use code::{
    ActivityPage, BlamePage, BranchesPage, CodePage, CodeSearchPage, CommitPage, CommitsPage, ComparePage,
    DeploymentsPage, NamedSymbol, PeoplePage, TagsPage, best_symbols, symbols_in_clone, symbols_in_file,
};
pub use codespaces::{CodespacesPage, new_codespace};
pub use create::{NewIssuePage, NewPullPage};
pub use discussions::{DiscussionPage, DiscussionsPage, NewDiscussionPage};
pub use drafts_page::DraftsPage;
pub use files::{DeletePage, EditPage, UploadPage};
pub use gists::{GistForm, GistPage, GistsPage, new_gist_with};
pub use home::{HomePage, Search as SearchFromHome};
pub use hub::{
    CloneGone, CloneInfo, ClonesChanged, How, Hub, IssueMoved, Open, RepoMoved, SettingsChanged, avatar, hub,
    open_link, picture,
};
pub use inbox::{FocusDone, FocusNext, FocusSnooze, FocusStep, InboxView, focus_bar, page_of};
pub use insights::InsightsPage;
pub use issue_document::IssueDocumentPage;
pub use leave::{Gap, leave, outside};
pub use local::{ClonesPage, LocalPage};
pub use nav::page_nav;
pub use packages::{PackageList, PackagePage};
pub use page::{AnyPage, Page};
pub use profile::ProfilePage;
pub use project::{ProjectFieldsPage, ProjectList, ProjectPage};
pub use releases::{EditReleasePage, ReleasesPage};
pub use repo_list::RepoList;
pub use repos::{ForksPage, ImportPage, NewRepoPage, PublishPage};
pub use route::{
    AppSettings, GistTab, InsightsTab, MY_ISSUES, MY_PULLS, Mark, Place, ProfileTab, PullTab, Route, Section,
    SecurityTab, SettingsTab,
};
pub use rules_page::{RuleForm, RulesPage};
pub use watching::WatchingPage;
pub use wiki::{WikiEditPage, WikiHistoryPage, WikiPage};

pub use repo_settings::RepoSettingsPage;
pub use search::SearchView;
pub use security::{
    AdvisoryDatabasePage, AdvisoryFormPage, AdvisoryPage, AlertPage, KnownAdvisoryPage, MyAlertsPage, SecurityPage,
};
pub use settings_page::SettingsPage;
pub use sign_in::{SignInAgain, SignInView, SignedIn};
pub use thread::{ThreadPage, state_icon};

/// The keyboard shortcuts every page brings along.
pub fn bind_keys(cx: &mut gpui_kit::App) {
    issue_document::bind_keys(cx);
    inbox::bind_keys(cx);
    thread::bind_keys(cx);
    search::bind_keys(cx);
    many::bind_keys(cx);
    thread::peek::bind_keys(cx);
    code::bind_keys(cx);
    actions::bind_keys(cx);
    agents::bind_keys(cx);
    editor::bind_keys(cx);
    create::bind_keys(cx);
    milestones::bind_keys(cx);
    labels::bind_keys(cx);
    local::bind_keys(cx);
    profile::bind_keys(cx);
    project::bind_keys(cx);
    home::bind_keys(cx);
    settings_page::bind_keys(cx);
    picker::bind_keys(cx);
    repos::bind_keys(cx);
    files::bind_keys(cx);
    gists::bind_keys(cx);
    drafts_page::bind_keys(cx);
    rules_page::bind_keys(cx);
}
