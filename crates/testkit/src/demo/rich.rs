//! Task lists, diagrams and formulas, as GitHub renders them.

use super::{DemoState, IssueData, escape_html};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd, html::push_html};
use serde_json::{Value, json};

/// Only what `plain` can't do needs this, so that everything else stays as it was.
pub(crate) fn is_rich(text: &str) -> bool {
    ["[ ] ", "[x] ", "[X] ", "```", "$$"].iter().any(|sign| text.contains(sign))
}

pub(crate) fn to_html(text: &str) -> String {
    let options =
        Options::ENABLE_TASKLISTS | Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_MATH;
    let math = |tex: &str, class: &str, fence: &str| {
        let tex = escape_html(tex);
        Event::Html(format!("<math-renderer class=\"{class}\">{fence}{tex}{fence}</math-renderer>").into())
    };
    let mut fence = None;
    let events = Parser::new_ext(text, options).filter_map(|event| match event {
        Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang))) if ["mermaid", "math"].contains(&&*lang) => {
            fence = Some((lang, String::new()));
            None
        }
        Event::Text(part) if fence.is_some() => {
            fence.as_mut()?.1.push_str(&part);
            None
        }
        Event::End(TagEnd::CodeBlock) if fence.is_some() => {
            let (lang, source) = fence.take()?;
            Some(match &*lang {
                "math" => math(&source, "js-display-math", "$$"),
                _ => {
                    let source = escape_html(&source);
                    Event::Html(format!("<section class=\"js-render-needs-enrichment render-needs-enrichment\" data-type=\"mermaid\"><div><pre lang=\"mermaid\">{source}</pre></div></section>").into())
                }
            })
        }
        Event::InlineMath(tex) => Some(math(&tex, "js-inline-math", "$")),
        Event::DisplayMath(tex) => Some(math(&tex, "js-display-math", "$$")),
        Event::TaskListMarker(done) => {
            let checked = if done { " checked" } else { "" };
            Some(Event::Html(
                format!("<input type=\"checkbox\" class=\"task-list-item-checkbox\" disabled{checked}> ").into(),
            ))
        }
        event => Some(event),
    });
    let mut out = String::new();
    push_html(&mut out, events);
    out
}

/// One comment on code: reading it, and changing its text.
pub(crate) fn review_comment(st: &mut DemoState, repo: &str, id: u64, body: Option<&str>) -> Option<(u16, Value)> {
    let of = st.issues.iter_mut().filter(|((r, _), _)| r == repo).flat_map(|(_, d)| &mut d.review_comments);
    let comment = of.into_iter().find(|c| c["id"].as_u64() == Some(id))?;
    if let Some(body) = body {
        let change: Value = serde_json::from_str(body).ok()?;
        let text = change["body"].as_str()?;
        comment["body_html"] = json!(super::to_html(text));
        comment["body"] = json!(text);
        comment["updated_at"] = json!(super::data::now_iso());
    }
    Some((200, comment.clone()))
}

pub(crate) fn issue_comment(st: &DemoState, repo: &str, id: u64) -> Option<(u16, Value)> {
    let mut of = st.issues.iter().filter(|((r, _), _)| r == repo).flat_map(|(_, d)| &d.timeline);
    of.find(|e| e["event"] == "commented" && e["id"].as_u64() == Some(id)).map(|e| (200, e.clone()))
}

const PLAN: &str = "## Before launch

- [x] Fuel the tanks
- [ ] Check the valves
  - [x] Left
  - [ ] Right
- [ ] Count down

> 1. [ ] Ask the crew

```md
- [ ] This is only an example
```

<details>
<summary>After launch</summary>

- [ ] Clean the pad

</details>

The burn takes $t = \\frac{m_0 - m_1}{\\dot m}$ seconds, and the speed it gives is

$$\\Delta v = v_e \\ln \\frac{m_0}{m_1} - \\int_0^t g \\cos\\theta \\, dt$$

```mermaid
flowchart LR
    A[Fuel] --> B{Valves fine?}
    B -->|Yes| C[Count down]
    B -->|No| D[Repair]
    D --> B
    C --> E((Launch))
```

```mermaid
sequenceDiagram
    participant C as Crew
    participant T as Tower
    C->>T: Ready for launch
    T-->>C: Count down starts
    Note over C,T: Ten seconds
```

```mermaid
this is no diagram
```

$$\\begin{aligned} a &= \\undefinedcommand{b} \\end{aligned}$$
";

/// An issue of the signed-in user with one of each.
pub(crate) fn launch_plan(user: &Value, other: &Value) -> IssueData {
    let created = super::data::days_ago(2);
    let page = "https://github.com/acme/website/issues/9";
    let reactions = super::data::empty_reactions();
    let theirs = "- [ ] Sam's box\n- [x] Another";
    let issue = json!({
        "id": 900, "node_id": "I_acme_website_9", "number": 9, "title": "Launch plan", "state": "open",
        "html_url": page, "user": user, "labels": [], "assignees": [], "milestone": null, "comments": 1,
        "created_at": created, "updated_at": created, "closed_at": null, "body": PLAN, "body_html": to_html(PLAN),
        "author_association": "MEMBER", "draft": false, "locked": false, "pull_request": null,
        "repository_url": "https://api.github.com/repos/acme/website", "reactions": reactions, "closed_by": null,
    });
    let timeline = vec![json!({
        "event": "commented", "id": 901, "node_id": "IC_901", "actor": other, "user": other,
        "body": theirs, "body_html": to_html(theirs), "created_at": created, "updated_at": created,
        "html_url": format!("{page}#issuecomment-901"), "author_association": "MEMBER", "reactions": reactions,
    })];
    IssueData {
        issue,
        pr: None,
        timeline,
        review_comments: vec![],
        files: vec![],
        commits: vec![],
        check_runs: json!({"total_count": 0, "check_runs": []}),
        status: json!({"state": "success", "total_count": 0, "statuses": []}),
        extra: None,
    }
}
