use serde_json::{Value, json};

use super::{DemoState, query_map};

const EXTRA: [(&str, &str); 9] = [
    ("umbrella/locked", "Internal deployment tools"),
    ("umbrella/archive", "Old release notes"),
    ("orbit/maps", "Star charts"),
    ("orbit/radio", "Satellite communications"),
    ("orbit/lab", ""),
    ("acme/launch", "Launch checklists"),
    ("moonbase/sensors", "Telemetry drivers"),
    ("moonbase/dashboard", "Mission control"),
    ("mona-dev/notes", "Field notes"),
];

pub fn seed(st: &mut DemoState) {
    let existing = ["acme/website", "moonbase/api", "moonbase/cli", "linus-k/orbit", "mona-dev/website"];
    for name in existing.into_iter().chain(EXTRA.map(|(name, _)| name)) {
        st.watching.insert(name.into(), "SUBSCRIBED".into());
    }
}

pub fn list(st: &DemoState, user: &Value, query: &str) -> Value {
    if user["id"] != 1 {
        return json!([]);
    }
    let mut names: Vec<_> =
        st.watching.iter().filter(|(_, level)| *level == "SUBSCRIBED").map(|(name, _)| name.as_str()).collect();
    names.sort_unstable();
    let params = query_map(query);
    let number = |key| params.get(key).and_then(|s| s.parse::<usize>().ok());
    let per = number("per_page").unwrap_or(30).clamp(1, 100);
    let start = number("page").unwrap_or(1).saturating_sub(1).saturating_mul(per);
    Value::Array(names.into_iter().skip(start).take(per).map(|name| {
        if let Some(repo) = st.repos.get(name) {
            return repo.clone();
        }
        let login = name.split('/').next().unwrap();
        let description = EXTRA.iter().find(|(n,d)| *n == name && !d.is_empty()).map(|(_,d)| d);
        json!({"full_name": name, "owner": {"login": login, "avatar_url": format!("https://github.com/{login}.png")},
            "private": name == "umbrella/locked", "archived": name == "umbrella/archive", "description": description})
    }).collect())
}

#[test]
fn subscriptions_follow_the_signed_in_user_and_changes() {
    use super::{Recorded, activity, data, handle_request, repos};
    use std::sync::Mutex;

    let mut st = data::build_state();
    repos::add_repos(&mut st);
    seed(&mut st);
    let (st, act) = (Mutex::new(st), Mutex::new(activity::build_activity()));
    let send = |account, method: &str, path: &str| {
        handle_request(
            &st,
            &act,
            &Recorded {
                method: method.into(),
                path: path.into(),
                body: String::new(),
                authorization: Some(format!("Bearer demo-{account}")),
                accept: None,
                if_none_match: None,
                status: 0,
            },
        )
        .unwrap()
    };
    let list = || send(1, "GET", "/user/subscriptions").1;
    assert_eq!(send(2, "GET", "/user/subscriptions"), (200, json!([])));
    let before = list();
    let rows = before.as_array().unwrap();
    assert!(rows.windows(2).all(|r| r[0]["full_name"].as_str() < r[1]["full_name"].as_str()));
    assert_eq!(send(1, "GET", "/user/subscriptions?per_page=1&page=2").1, json!([rows[1]]));
    assert_eq!(send(1, "DELETE", "/repos/umbrella/locked/subscription").0, 403);
    assert_eq!(send(1, "DELETE", "/repos/moonbase/cli/subscription").0, 204);
    assert_eq!(list().as_array().unwrap().len(), rows.len() - 1);
}
