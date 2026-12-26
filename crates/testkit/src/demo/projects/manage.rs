//! Project settings and creation in the demo.
use super::*;

pub(super) fn handle(st: &mut DemoState, q: &str, vars: &Value, viewer: &str) -> Option<(u16, Value)> {
    let projects = &mut st.projects.projects;
    let ok = |data: Value| Some((200, json!({"data":data})));
    let refused = || Some((200, json!({"errors":[{"message":"You cannot change this project."}]})));
    if q.contains("ProjectOwnerId") {
        return ok(json!({"repositoryOwner":{"id":vars["login"]}}));
    }
    if q.contains("ProjectRepositories") {
        let offset = cursor_offset(vars["after"].as_str());
        let project = projects
            .iter()
            .find(|p| p.owner == vars["owner"] && p.number == vars["number"])
            .map(|p| json!({"repositories":repositories(p,offset)}));
        return ok(json!({"repositoryOwner":{"projectV2":project}}));
    }
    if q.contains("ProjectWorkflows") {
        let nodes = json!([{"name":"Item closed","enabled":true},{"name":"Auto-archive items","enabled":false}]);
        let project = projects
            .iter()
            .find(|p| p.owner == vars["owner"] && p.number == vars["number"])
            .map(|_| json!({"workflows":{"nodes":nodes,"pageInfo":{"hasNextPage":false}}}));
        return ok(json!({"repositoryOwner":{"projectV2":project}}));
    }
    let input = &vars["input"];
    let id = &input["projectId"];
    if q.contains("createProjectV2(") || q.contains("copyProjectV2(") {
        let owner = input["ownerId"].as_str()?;
        if owner != "acme" && owner != viewer {
            return refused();
        }
        let number = projects.iter().filter(|p| p.owner == owner).map(|p| p.number).max().unwrap_or_default() + 1;
        let key = format!("PVT_{owner}_{number}");
        let mut new = DemoProject {
            id: key.clone(),
            number,
            owner: owner.into(),
            owner_kind: if owner == "acme" { "Organization" } else { "User" }.into(),
            title: input["title"].as_str()?.into(),
            short_description: None,
            readme: None,
            closed: false,
            public: false,
            template: false,
            updated_at: now_iso(),
            status_updates: vec![],
            linked_repos: vec![],
            fields: vec![plain_field(&format!("{key}_title"), "Title", "TITLE")],
            views: vec![DemoView {
                id: format!("{key}_view"),
                number: 1,
                name: "Table".into(),
                layout: "TABLE_LAYOUT".into(),
                filter: None,
                fields: vec![format!("{key}_title")],
                group_by: vec![],
                columns_by: vec![],
                sort_by: vec![],
            }],
            items: vec![],
        };
        let root = if q.contains("copyProjectV2(") {
            let Some(src) = projects.iter().find(|p| p.id == *id) else { return refused() };
            new.fields = src.fields.clone();
            new.views = src.views.clone();
            new.readme = src.readme.clone();
            new.short_description = src.short_description.clone();
            if input["includeDraftIssues"] == true {
                for mut item in src.items.iter().filter(|i| !i.is_archived).cloned() {
                    if let Some(DemoContent::Draft { id, .. }) = &mut item.content {
                        *id = format!("{key}_{id}");
                        item.id = format!("{key}_{}", item.id);
                        new.items.push(item);
                    }
                }
            }
            // Field and view edits address nodes by id alone.
            let fresh = |id: &mut String| *id = format!("{key}_{id}");
            for field in &mut new.fields {
                fresh(&mut field.id);
            }
            for view in &mut new.views {
                fresh(&mut view.id);
                for id in view.fields.iter_mut().chain(&mut view.group_by).chain(&mut view.columns_by) {
                    fresh(id);
                }
                for (id, _) in &mut view.sort_by {
                    fresh(id);
                }
            }
            for item in &mut new.items {
                item.values = item.values.drain().map(|(id, value)| (format!("{key}_{id}"), value)).collect();
            }
            "copyProjectV2"
        } else {
            "createProjectV2"
        };
        let result = ok(json!({(root):{"projectV2":card_json(&new)}}));
        projects.push(new);
        return result;
    }
    // "unmark…" comes before "mark…", which it contains.
    let name = [
        "updateProjectV2",
        "deleteProjectV2",
        "unmarkProjectV2AsTemplate",
        "markProjectV2AsTemplate",
        "unlinkProjectV2FromRepository",
        "linkProjectV2ToRepository",
    ]
    .into_iter()
    .find(|n| q.contains(&format!("{n}(")))?;
    let Some(index) = projects.iter().position(|p| p.id == *id) else { return refused() };
    let p = &mut projects[index];
    p.updated_at = now_iso();
    match name {
        "deleteProjectV2" => {
            projects.remove(index);
        }
        "markProjectV2AsTemplate" | "unmarkProjectV2AsTemplate" => {
            if p.owner_kind != "Organization" {
                return refused();
            }
            p.template = name == "markProjectV2AsTemplate";
        }
        "linkProjectV2ToRepository" | "unlinkProjectV2FromRepository" => {
            let Some((repo, _)) = st.repos.iter().find(|(_, r)| r["node_id"] == input["repositoryId"]) else {
                return refused();
            };
            if name == "unlinkProjectV2FromRepository" {
                p.linked_repos.retain(|r| r != repo);
            } else if !p.linked_repos.contains(repo) {
                p.linked_repos.push(repo.clone());
            }
        }
        _ => {
            if let Some(t) = input["title"].as_str() {
                p.title = t.into()
            }
            if let Some(d) = input["shortDescription"].as_str() {
                p.short_description = Some(d.into())
            }
            if let Some(r) = input["readme"].as_str() {
                p.readme = Some(r.into())
            }
            if let Some(c) = input["closed"].as_bool() {
                p.closed = c
            }
            if let Some(v) = input["public"].as_bool() {
                p.public = v
            }
        }
    }
    ok(json!({(name):{"clientMutationId":null}}))
}

pub(super) fn repositories(project: &DemoProject, start: usize) -> Value {
    let nodes: Vec<_> = project.linked_repos.iter().skip(start).take(50).map(|r| json!({"nameWithOwner":r})).collect();
    let end = start + nodes.len();
    let more = end < project.linked_repos.len();
    json!({"nodes":nodes,"pageInfo":{"hasNextPage":more,"endCursor":more.then(||format!("c:{end}"))}})
}
