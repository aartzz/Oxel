use super::{DemoState, create_pull};
use serde_json::{Value, json};

const REPO: &str = "acme/website";

pub(super) fn seed(st: &mut DemoState) {
    let user = st.users["demo-1"].clone();
    for (head, title) in [
        ("nav", "Make navigation accessible"),
        ("docs", "Refresh the getting started guide"),
        ("mobile", "Fit pricing cards on small screens"),
    ] {
        let body = json!({"title":title,"head":head,"base":"main"});
        if let Some((201, pr)) = create_pull(st, REPO, &user, &body.to_string()) {
            change(st, pr["node_id"].as_str().unwrap_or_default(), true, false);
        }
    }
}

pub(super) fn change(st: &mut DemoState, id: &str, queued: bool, jump: bool) {
    let Some(((repo, number), d)) =
        st.issues.iter_mut().find(|(_, d)| d.extra.as_ref().is_some_and(|e| e.node_id == id))
    else {
        return;
    };
    if let Some(ex) = &mut d.extra {
        ex.queued = queued
    }
    if repo != REPO {
        return;
    }
    st.queue.retain(|(n, _)| n != number);
    if queued {
        let index = if jump { 0 } else { st.queue.len() };
        st.queue.insert(index, (*number, jump));
    }
}

pub(super) fn answer(st: &DemoState, vars: &Value) -> Value {
    let nodes=st.queue.iter().enumerate().filter_map(|(i,(number,jump))|{
 let pr=st.issues.get(&(REPO.into(),*number))?.pr.as_ref()?;
 let (state,checks)=match i{0=>("MERGEABLE","SUCCESS"),1=>("AWAITING_CHECKS","PENDING"),_=>("QUEUED","EXPECTED")};
 Some(json!({"id":format!("entry-{number}"),"position":i+1,"state":state,"jump":jump,"solo":i==2,
 "enqueuedAt":pr["created_at"],"estimatedTimeToMerge":(i+1)*360,"enqueuer":{"login":"sam-work"},
 "headCommit":{"oid":pr["head"]["sha"],"statusCheckRollup":{"state":checks}},
 "pullRequest":{"id":pr["node_id"],"number":number,"title":pr["title"],"author":{"login":pr["user"]["login"]},"headRefOid":pr["head"]["sha"],"viewerCanUpdate":true,"isDraft":false}}))
 }).collect::<Vec<_>>();
    let queue=(vars["owner"]=="acme"&&vars["name"]=="website"&&vars["branch"]=="main").then(||json!({"id":"website-main","nextEntryEstimatedTimeToMerge":(!nodes.is_empty()).then_some(360),"entries":{"totalCount":nodes.len(),"nodes":nodes,"pageInfo":{"hasNextPage":false}}}));
    json!({"data":{"repository":{"viewerPermission":"WRITE","isArchived":false,"mergeQueue":queue}}})
}
