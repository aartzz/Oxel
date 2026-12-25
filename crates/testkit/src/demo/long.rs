//! An issue with a thousand comments for testing long threads and timeline paging.

use serde_json::{Value, json};

use super::{
    DemoState, IssueData,
    data::{empty_reactions, hours_ago, user},
};

pub const LONG_REPO: &str = "moonbase/api";
pub const LONG_NUMBER: u64 = 109;
pub const LONG_FIRST_COMMENT: u64 = 900_000;
const COMMENT_COUNT: usize = 1_000;
const FIRST_EVENT_ID: u64 = 910_000;

fn people() -> [Value; 10] {
    [
        user(1, "mona-dev", "Mona Dev", "User"),
        user(2, "sam-work", "Sam Work", "User"),
        user(3, "ada", "Ada Lin", "User"),
        user(4, "linus-k", "Linus K", "User"),
        user(5, "priya-ops", "Priya Ops", "User"),
        user(99, "rocket-bot[bot]", "Rocket Bot", "Bot"),
        user(6, "sam-r", "Sam R", "User"),
        user(7, "dependabot[bot]", "Dependabot", "Bot"),
        user(8, "ada-l", "Ada", "User"),
        user(9, "nina-qa", "Nina QA", "User"),
    ]
}

fn label(i: usize) -> Value {
    const LABELS: [(&str, &str, &str); 4] = [
        ("performance", "0e8a16", "Latency or throughput improvement"),
        ("telemetry", "1d76db", "Telemetry pipeline and framing"),
        ("needs-triage", "d93f0b", "Needs reproduction or owner"),
        ("documentation", "0075ca", "Documentation updates"),
    ];
    let (name, color, desc) = LABELS[i % LABELS.len()];
    json!({"node_id": format!("L_{name}"), "name": name, "color": color, "description": desc})
}

fn comment_content(n: usize) -> (String, String) {
    if n == 500 {
        let body = format!(
            "Comment {n}: Midpoint rollout checklist before we flip the flag on staging.\n\n\
             - [x] Verify frame decoder handles backpressure\n\
             - [x] Capture 24h heap profile on canary\n\
             - [ ] Enable ring buffer compaction in production\n\
             - [ ] Publish migration notes for downstream consumers"
        );
        let html = format!(
            "<p>Comment {n}: Midpoint rollout checklist before we flip the flag on staging.</p>\n\
             <ul class=\"contains-task-list\">\n\
             <li class=\"task-list-item\"><input type=\"checkbox\" class=\"task-list-item-checkbox\" disabled checked> Verify frame decoder handles backpressure</li>\n\
             <li class=\"task-list-item\"><input type=\"checkbox\" class=\"task-list-item-checkbox\" disabled checked> Capture 24h heap profile on canary</li>\n\
             <li class=\"task-list-item\"><input type=\"checkbox\" class=\"task-list-item-checkbox\" disabled> Enable ring buffer compaction in production</li>\n\
             <li class=\"task-list-item\"><input type=\"checkbox\" class=\"task-list-item-checkbox\" disabled> Publish migration notes for downstream consumers</li>\n\
             </ul>"
        );
        return (body, html);
    }

    match n % 6 {
        0 => (
            format!("Comment {n}: Confirmed on staging node {}, latency stayed under 5 ms.", n % 12 + 1),
            format!("<p>Comment {n}: Confirmed on staging node {}, latency stayed under 5 ms.</p>", n % 12 + 1),
        ),
        1 => {
            let body = format!(
                "Comment {n}: I replayed the capture from orbit window {n} against the updated decoder.\n\n\
                 The steady-state throughput looks solid, though burst recovery still allocates more buffers than expected \
                 when three ground stations reconnect at once.\n\n\
                 A few concrete notes from the run:\n\n\
                 - Peak queue depth reached {} frames before draining.\n\
                 - Checksum mismatches dropped to zero after the framing fix.\n\
                 - Memory settled back to baseline within 40 seconds.\n\n\
                 Let's keep the diagnostic counters enabled until the next release cut.",
                120 + (n % 80)
            );
            let html = format!(
                "<p>Comment {n}: I replayed the capture from orbit window {n} against the updated decoder.</p>\n\
                 <p>The steady-state throughput looks solid, though burst recovery still allocates more buffers than expected \
                 when three ground stations reconnect at once.</p>\n\
                 <p>A few concrete notes from the run:</p>\n\
                 <ul>\n\
                 <li>Peak queue depth reached {} frames before draining.</li>\n\
                 <li>Checksum mismatches dropped to zero after the framing fix.</li>\n\
                 <li>Memory settled back to baseline within 40 seconds.</li>\n\
                 </ul>\n\
                 <p>Let's keep the diagnostic counters enabled until the next release cut.</p>",
                120 + (n % 80)
            );
            (body, html)
        }
        2 => {
            let cap = 64 + (n % 64);
            let body = format!(
                "Comment {n}: Here is the bounded drain helper that stopped the tail spike:\n\n\
                 ```rust\n\
                 pub fn drain_window(buf: &mut Vec<u64>, limit: usize) -> usize {{\n\
                     let take = buf.len().min(limit.min({cap}));\n\
                     buf.drain(..take).count()\n\
                 }}\n\
                 ```"
            );
            let html = format!(
                "<p>Comment {n}: Here is the bounded drain helper that stopped the tail spike:</p>\n\
                 <div class=\"highlight highlight-source-rust\"><pre>\
                 <span class=\"pl-k\">pub</span> <span class=\"pl-k\">fn</span> <span class=\"pl-en\">drain_window</span>\
                 (<span class=\"pl-smi\">buf</span>: <span class=\"pl-k\">&amp;mut</span> <span class=\"pl-en\">Vec</span>&lt;<span class=\"pl-k\">u64</span>&gt;, \
                 <span class=\"pl-smi\">limit</span>: <span class=\"pl-k\">usize</span>) -&gt; <span class=\"pl-k\">usize</span> {{\n\
                     <span class=\"pl-k\">let</span> take = buf.<span class=\"pl-en\">len</span>().<span class=\"pl-en\">min</span>(limit.<span class=\"pl-en\">min</span>(<span class=\"pl-c1\">{cap}</span>));\n\
                     buf.<span class=\"pl-en\">drain</span>(..take).<span class=\"pl-en\">count</span>()\n\
                 }}</pre></div>"
            );
            (body, html)
        }
        3 => {
            let body = format!(
                "Comment {n}: Following up on the earlier thread:\n\n\
                 > Keep the wire format backwards-compatible for at least two minor releases.\n\n\
                 Agreed. We can gate the compact header behind capability bit {} so older clients keep parsing cleanly.",
                n % 7 + 1
            );
            let html = format!(
                "<p>Comment {n}: Following up on the earlier thread:</p>\n\
                 <blockquote><p>Keep the wire format backwards-compatible for at least two minor releases.</p></blockquote>\n\
                 <p>Agreed. We can gate the compact header behind capability bit {} so older clients keep parsing cleanly.</p>",
                n % 7 + 1
            );
            (body, html)
        }
        4 => {
            let p50 = 1.2 + (n % 5) as f64 * 0.1;
            let p99 = 4.0 + (n % 7) as f64 * 0.3;
            let body = format!(
                "Comment {n}: Benchmark comparison after batch {n}:\n\n\
                 | Metric | Before | After |\n\
                 | :--- | ---: | ---: |\n\
                 | p50 latency | {:.1} ms | {:.1} ms |\n\
                 | p99 latency | {:.1} ms | {:.1} ms |",
                p50 + 0.6,
                p50,
                p99 + 1.4,
                p99
            );
            let html = format!(
                "<p>Comment {n}: Benchmark comparison after batch {n}:</p>\n\
                 <table>\n\
                 <thead><tr><th align=\"left\">Metric</th><th align=\"right\">Before</th><th align=\"right\">After</th></tr></thead>\n\
                 <tbody>\n\
                 <tr><td align=\"left\">p50 latency</td><td align=\"right\">{:.1} ms</td><td align=\"right\">{:.1} ms</td></tr>\n\
                 <tr><td align=\"left\">p99 latency</td><td align=\"right\">{:.1} ms</td><td align=\"right\">{:.1} ms</td></tr>\n\
                 </tbody>\n\
                 </table>",
                p50 + 0.6,
                p50,
                p99 + 1.4,
                p99
            );
            (body, html)
        }
        _ => (
            format!(
                "Comment {n}: Checked `telemetry::frame` against fixture #{n}. Everything decoded without warnings."
            ),
            format!(
                "<p>Comment {n}: Checked <code>telemetry::frame</code> against fixture #{n}. Everything decoded without warnings.</p>"
            ),
        ),
    }
}

/// The issue JSON for the thousand-comment thread.
pub fn issue() -> Value {
    let people = people();
    let created = hours_ago(COMMENT_COUNT as u64 + 2);
    let updated = hours_ago(1);
    json!({
        "id": 109_000,
        "node_id": "I_moonbase_api_109",
        "number": LONG_NUMBER,
        "title": "A thread with a thousand comments",
        "state": "open",
        "html_url": format!("https://github.com/{LONG_REPO}/issues/{LONG_NUMBER}"),
        "user": people[0],
        "labels": [label(0), label(1)],
        "assignees": [people[1]],
        "milestone": null,
        "comments": COMMENT_COUNT,
        "created_at": created,
        "updated_at": updated,
        "body": "Tracking long-running telemetry decoder discussion across releases.",
        "body_html": "<p>Tracking long-running telemetry decoder discussion across releases.</p>",
        "author_association": "MEMBER",
        "draft": false,
        "locked": false,
        "pull_request": null,
        "repository_url": format!("https://api.github.com/repos/{LONG_REPO}"),
        "reactions": empty_reactions(),
    })
}

/// The timeline JSON events: 1,000 comments spaced an hour apart, plus a `labeled` event every 50th comment.
pub fn timeline() -> Vec<Value> {
    let people = people();
    let mut events = Vec::with_capacity(COMMENT_COUNT + COMMENT_COUNT / 50);
    for idx in 0..COMMENT_COUNT {
        let n = idx + 1;
        let id = LONG_FIRST_COMMENT + idx as u64;
        let author = &people[idx % people.len()];
        let at = hours_ago((COMMENT_COUNT - idx) as u64);
        let (body, body_html) = comment_content(n);
        events.push(json!({
            "event": "commented",
            "id": id,
            "node_id": format!("IC_{id}"),
            "actor": author,
            "user": author,
            "body": body,
            "body_html": body_html,
            "created_at": at,
            "updated_at": at,
            "html_url": format!("https://github.com/{LONG_REPO}/issues/{LONG_NUMBER}#issuecomment-{id}"),
            "author_association": if idx % people.len() < 5 { "MEMBER" } else { "CONTRIBUTOR" },
            "reactions": empty_reactions(),
        }));
        if n % 50 == 0 {
            let ev_id = FIRST_EVENT_ID + (n / 50) as u64;
            events.push(json!({
                "event": "labeled",
                "id": ev_id,
                "actor": &people[(n / 50) % people.len()],
                "label": label(n / 50),
                "created_at": at,
            }));
        }
    }
    events
}

pub(crate) fn install(st: &mut DemoState) {
    st.issues.insert(
        (LONG_REPO.into(), LONG_NUMBER),
        IssueData {
            issue: issue(),
            pr: None,
            timeline: timeline(),
            review_comments: vec![],
            files: vec![],
            commits: vec![],
            check_runs: json!({"total_count": 0, "check_runs": []}),
            status: json!({"state": "success", "total_count": 0, "statuses": []}),
            extra: None,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    fn agent() -> ureq::Agent {
        ureq::Agent::config_builder().http_status_as_error(false).build().into()
    }

    fn get_with_link(a: &ureq::Agent, url: &str) -> (u16, Option<String>, Value) {
        let mut r = a.get(url).header("Authorization", "Bearer demo-1").call().unwrap();
        let status = r.status().as_u16();
        let link = r.headers().get("Link").and_then(|v| v.to_str().ok()).map(String::from);
        let text = r.body_mut().read_to_string().unwrap();
        let body: Value = serde_json::from_str(&text).unwrap();
        (status, link, body)
    }

    fn next_link(link: &str) -> Option<String> {
        link.split(',').find_map(|part| {
            let (url, rel) = part.split_once(';')?;
            rel.contains("rel=\"next\"").then(|| url.trim().trim_start_matches('<').trim_end_matches('>').to_string())
        })
    }

    #[test]
    fn generator_shape_is_deterministic() {
        let events = timeline();
        let comments: Vec<&Value> = events.iter().filter(|e| e["event"] == "commented").collect();
        let labeled: Vec<&Value> = events.iter().filter(|e| e["event"] == "labeled").collect();
        assert_eq!(comments.len(), 1_000);
        assert_eq!(labeled.len(), 20);
        assert_eq!(comments[0]["id"], LONG_FIRST_COMMENT);
        assert_eq!(comments[999]["id"], LONG_FIRST_COMMENT + 999);
        assert!(comments[499]["body"].as_str().unwrap().contains("- [x]"));
        assert!(comments[499]["body_html"].as_str().unwrap().contains("contains-task-list"));
        assert!(comments[999]["body"].as_str().unwrap().starts_with("Comment 1000:"));
    }

    #[test]
    fn timeline_pages_with_link_and_supports_post_and_edit() {
        let gh = demo::start_on(0);
        let base = gh.url();
        let a = agent();

        let mut url = format!("{base}/repos/{LONG_REPO}/issues/{LONG_NUMBER}/timeline?per_page=100");
        let mut total = 0usize;
        let mut pages = 0usize;
        let last_len = loop {
            let (status, link, body) = get_with_link(&a, &url);
            assert_eq!(status, 200);
            let arr = body.as_array().unwrap();
            total += arr.len();
            pages += 1;
            match link.as_deref().and_then(next_link) {
                Some(next) => url = next,
                None => break arr.len(),
            }
        };
        assert_eq!(pages, 11);
        assert_eq!(total, 1_020);
        assert_eq!(last_len, 20);

        // Posting a new comment appends it at the end of the last page.
        let mut posted = a
            .post(&format!("{base}/repos/{LONG_REPO}/issues/{LONG_NUMBER}/comments"))
            .header("Authorization", "Bearer demo-1")
            .header("Content-Type", "application/json")
            .send(json!({"body": "Comment 1001: appended"}).to_string())
            .unwrap();
        assert_eq!(posted.status().as_u16(), 201);
        let posted_body: Value = serde_json::from_str(&posted.body_mut().read_to_string().unwrap()).unwrap();
        let posted_id = posted_body["id"].as_u64().unwrap();

        let (status, link, tail) =
            get_with_link(&a, &format!("{base}/repos/{LONG_REPO}/issues/{LONG_NUMBER}/timeline?per_page=100&page=11"));
        assert_eq!(status, 200);
        assert!(link.is_none());
        let tail = tail.as_array().unwrap();
        assert_eq!(tail.len(), 21);
        assert_eq!(tail.last().unwrap()["id"], posted_id);

        // Editing an existing comment in the long issue updates it in place.
        let edit_id = LONG_FIRST_COMMENT + 499;
        let edited = a
            .patch(&format!("{base}/repos/{LONG_REPO}/issues/comments/{edit_id}"))
            .header("Authorization", "Bearer demo-1")
            .header("Content-Type", "application/json")
            .send(json!({"body": "Comment 500: edited"}).to_string())
            .unwrap();
        assert_eq!(edited.status().as_u16(), 200);
        let (_, _, page6) =
            get_with_link(&a, &format!("{base}/repos/{LONG_REPO}/issues/{LONG_NUMBER}/timeline?per_page=100&page=6"));
        let found = page6.as_array().unwrap().iter().find(|e| e["id"] == edit_id).unwrap();
        assert_eq!(found["body"], "Comment 500: edited");
    }
}
