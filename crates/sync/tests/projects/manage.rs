use super::*;
use sync::projects::{NewProject, SettingsChange as Edit};

fn new(copy: bool, drafts: bool) -> Action {
    Action::CreateProject(NewProject {
        owner: "acme".into(),
        title: "Next flight".into(),
        copy_from: copy.then(|| "PVT_acme_1".into()),
        include_drafts: drafts,
    })
}

#[test]
fn blank_and_copies_return_the_new_number_and_only_copy_drafts_when_requested() {
    let w = World::demo();
    w.fetch(projects::of_owner("acme", false, "", None));
    for (copy, drafts) in [(false, false), (true, false), (true, true)] {
        let id = w.engine.create(1, new(copy, drafts)).unwrap();
        w.wait_outbox_empty();
        let created = w.store.setting::<sync::Created>(&format!("created:{id}")).unwrap().unwrap();
        assert!(created.number > 1);
        let want = projects::project("acme", created.number);
        w.fetch(want.clone());
        let answer: ProjectAnswer = w.store.page_as(1, &want.key()).unwrap().unwrap();
        let p = answer.project().unwrap();
        assert_eq!(p.title, "Next flight");
        assert_eq!(p.fields.len() > 1, copy);
        let want = projects::items("acme", created.number, "", None);
        w.fetch(want.clone());
        let page: ItemsAnswer = w.store.page_as(1, &want.key()).unwrap().unwrap();
        assert_eq!(page.items().unwrap().total_count > 0, drafts);
    }
}

#[test]
fn an_uncertain_create_or_copy_stays_failed_without_a_second_mutation() {
    let w = World::custom();
    w.github.on_any(|r| {
        if r.path != "/graphql" {
            return None;
        }
        if r.body.contains("ProjectOwnerId") {
            return Some((200, json!({"data":{"repositoryOwner":{"id":"O"}}})));
        }
        r.body.contains("mutation").then(|| (503, json!({"message":"lost reply"})))
    });
    for copy in [false, true] {
        let id = w.engine.create(1, new(copy, false)).unwrap();
        until("uncertain mutation", || {
            w.store.outbox(Some(1)).unwrap().iter().any(|e| e.id as u64 == id && e.state == OutboxState::Failed)
        });
    }
    for name in ["createProjectV2(", "copyProjectV2("] {
        assert_eq!(w.github.requests().iter().filter(|r| r.path == "/graphql" && r.body.contains(name)).count(), 1);
    }
}

#[test]
fn settings_reach_the_demo_and_workflows_are_readable() {
    let w = World::demo();
    let want = projects::workflows("acme", 1, None);
    w.fetch(want.clone());
    let answer: github::projects::WorkflowsAnswer = w.store.page_as(1, &want.key()).unwrap().unwrap();
    assert_eq!(
        answer.workflows().unwrap().iter().flatten().map(|f| f.enabled).collect::<Vec<_>>(),
        [Some(true), Some(false)]
    );
    w.fetch(projects::project("acme", 1));
    let list = projects::of_repo("acme/rocket", false, "", None);
    w.fetch(list.clone());
    w.act(ProjectChange::Settings(Edit::Update {
        title: Some("Flight".into()),
        short_description: Some(String::new()),
        readme: None,
        public: Some(false),
    }));
    let cards: ProjectsAnswer = w.store.page_as(1, &list.key()).unwrap().unwrap();
    assert_eq!(cards.owner.unwrap().projects.nodes[0].as_ref().unwrap().title, "Flight");
    w.act(ProjectChange::Settings(Edit::Template(true)));
    w.act(ProjectChange::Settings(Edit::LinkRepo { repo: "acme/website".into() }));
    w.wait_outbox_empty();
    w.fetch(projects::project("acme", 1));
    let answer = w.project();
    let p = answer.project().unwrap();
    assert!(p.template && !p.public);
    assert!(p.readme.is_some());
    assert_eq!(p.short_description.as_deref(), Some(""));
    assert_eq!(p.repositories.iter().filter(|r| r.name_with_owner == "acme/website").count(), 1);
    let request =
        w.github.requests().into_iter().find(|r| r.path == "/graphql" && r.body.contains("updateProjectV2(")).unwrap();
    let body: Value = serde_json::from_str(&request.body).unwrap();
    assert_eq!(
        body["variables"]["input"],
        json!({"projectId":"PVT_acme_1","title":"Flight","shortDescription":"","public":false})
    );
    let of_website = projects::of_repo("acme/website", false, "", None);
    w.fetch(of_website.clone());
    let listed = || w.store.page(1, &of_website.key()).unwrap().unwrap().body.contains("PVT_acme_1");
    assert!(listed());
    w.act(ProjectChange::Settings(Edit::Template(false)));
    w.act(ProjectChange::Settings(Edit::UnlinkRepo { repo: "acme/website".into() }));
    assert!(!listed());
    w.wait_outbox_empty();
    w.fetch(projects::project("acme", 1));
    let answer = w.project();
    let p = answer.project().unwrap();
    assert!(!p.template && !p.repositories.iter().any(|r| r.name_with_owner == "acme/website"));
    w.act(ProjectChange::Settings(Edit::DeleteProject));
    w.wait_outbox_empty();
    w.fetch(projects::project("acme", 1));
    assert!(w.project().project().is_none());
}

#[test]
fn refused_settings_restore_the_project() {
    let w = World::custom();
    w.github.on_graphql(
        "query Project(",
        json!({"data":{"repositoryOwner":{"projectV2":{"id":"PVT_acme_1","title":"Before","template":null}}}}),
    );
    w.github.on_graphql("updateProjectV2(", json!({"errors":[{"type":"FORBIDDEN","message":"No access"}]}));
    w.fetch(projects::project("acme", 1));
    w.act(ProjectChange::Settings(Edit::Update {
        title: Some("After".into()),
        short_description: None,
        readme: None,
        public: None,
    }));
    until("refusal", || w.store.outbox(Some(1)).unwrap().iter().any(|e| e.state == OutboxState::Failed));
    until("old title", || w.project().project().unwrap().title == "Before");
}
