//! Task lists, diagrams and formulas, as GitHub renders them.

use super::{DemoState, IssueData, escape_html};
use crate::FakeGitHub;
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd, html::push_html};
use serde_json::{Value, json};
use std::collections::HashMap;

/// Only what `plain` can't do needs this, so that everything else stays as it was.
pub(crate) fn is_rich(text: &str) -> bool {
    ["[ ] ", "[x] ", "[X] ", "```", "$$", "[^"].iter().any(|sign| text.contains(sign))
}

pub(crate) fn to_html(text: &str) -> String {
    let options = Options::ENABLE_TASKLISTS
        | Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_MATH
        | Options::ENABLE_FOOTNOTES;
    let math = |tex: &str, class: &str, fence: &str| {
        let tex = escape_html(tex);
        Event::Html(format!("<math-renderer class=\"{class}\">{fence}{tex}{fence}</math-renderer>").into())
    };
    let mut fence: Option<(String, String)> = None;
    let mut fn_order: Vec<String> = Vec::new();
    let mut fn_defs: HashMap<String, Vec<Event<'_>>> = HashMap::new();
    let mut cur_fn: Option<String> = None;
    let mut main_events: Vec<Event<'_>> = Vec::new();
    let mut raw: Vec<Event<'_>> = Parser::new_ext(text, options).collect();
    // Convert standalone bare .mp4 URL paragraphs into GitHub's <details><video> block.
    let mut i = 0;
    while i + 2 < raw.len() {
        let is_video = matches!(&raw[i], Event::Start(Tag::Paragraph))
            && matches!(&raw[i + 2], Event::End(TagEnd::Paragraph))
            && matches!(&raw[i + 1], Event::Text(s) if is_mp4_url(s));
        if is_video && let Event::Text(url) = &raw[i + 1] {
            let url = url.trim();
            let name = escape_html(url.rsplit('/').next().unwrap_or("clip.mp4"));
            let url = escape_html(url);
            let html = format!(
                "<details open class=\"details-reset border rounded-2\"><summary>{name}</summary><video src=\"{url}\" controls muted class=\"d-block rounded-bottom-2\"></video></details>\n"
            );
            raw.splice(i..=i + 2, [Event::Html(html.into())]);
        }
        i += 1;
    }
    for event in raw {
        if let Some(label) = cur_fn.clone() {
            if matches!(event, Event::End(TagEnd::FootnoteDefinition)) {
                cur_fn = None;
            } else {
                fn_defs.entry(label).or_default().push(event);
            }
            continue;
        }
        let mapped = match event {
            Event::Start(Tag::FootnoteDefinition(label)) => {
                cur_fn = Some(label.into_string());
                None
            }
            Event::FootnoteReference(label) => {
                let label = label.into_string();
                let idx = match fn_order.iter().position(|x| x == &label) {
                    Some(pos) => pos + 1,
                    None => {
                        fn_order.push(label.clone());
                        fn_order.len()
                    }
                };
                let id = escape_html(&label);
                Some(Event::Html(
                    format!(
                        "<sup><a href=\"#user-content-fn-{id}-abc\" id=\"user-content-fnref-{id}-abc\" data-footnote-ref aria-describedby=\"footnote-label\">{idx}</a></sup>"
                    )
                    .into(),
                ))
            }
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang)))
                if ["mermaid", "math", "geojson", "topojson", "stl"].contains(&&*lang) =>
            {
                fence = Some((lang.into_string(), String::new()));
                None
            }
            Event::Text(part) if fence.is_some() => {
                fence.as_mut().unwrap().1.push_str(&part);
                None
            }
            Event::End(TagEnd::CodeBlock) if fence.is_some() => {
                let (lang, source) = fence.take().unwrap();
                Some(match lang.as_str() {
                    "math" => math(&source, "js-display-math", "$$"),
                    kind => {
                        let source = escape_html(&source);
                        Event::Html(
                            format!(
                                "<section class=\"js-render-needs-enrichment render-needs-enrichment\" data-type=\"{kind}\"><div><pre lang=\"{kind}\">{source}</pre></div></section>"
                            )
                            .into(),
                        )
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
        };
        if let Some(ev) = mapped {
            main_events.push(ev);
        }
    }
    let mut out = String::new();
    push_html(&mut out, main_events.into_iter());
    if !fn_defs.is_empty() {
        out.push_str("<section data-footnotes class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2><ol>");
        for label in &fn_order {
            if let Some(evs) = fn_defs.remove(label) {
                let mut body = String::new();
                push_html(&mut body, evs.into_iter());
                let id = escape_html(label);
                let backref = format!(
                    " <a href=\"#user-content-fnref-{id}-abc\" data-footnote-backref class=\"data-footnote-backref\"><g-emoji>↩</g-emoji></a>"
                );
                let trimmed = body.trim_end();
                let item = if let Some(prefix) = trimmed.strip_suffix("</p>") {
                    format!("{prefix}{backref}</p>")
                } else {
                    format!("{trimmed}{backref}")
                };
                out.push_str(&format!("<li id=\"user-content-fn-{id}-abc\">{item}</li>"));
            }
        }
        out.push_str("</ol></section>");
    }
    out
}

fn is_mp4_url(s: &str) -> bool {
    let s = s.trim();
    (s.starts_with("http://") || s.starts_with("https://")) && s.ends_with(".mp4") && !s.contains(char::is_whitespace)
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
gitGraph
    commit id: \"Pad\"
    branch telemetry
    commit id: \"Sensors\"
    checkout main
    commit id: \"Fuel\"
    merge telemetry tag: \"v1.0\"
```

```mermaid
mindmap
  root((Launch))
    Crew
      Training
      Suits
    Rocket
      Engine
      Tank
    Weather
```

```mermaid
journey
    title Launch day
    section Morning
      Wake up: 3: Crew
      Breakfast: 5: Crew, Tower
    section Noon
      Fly: 5: Crew
```

```mermaid
timeline
    title Rockets so far
    2024 : Paper : Water
    2025 : Steel
    2026 : Orbit
```

```mermaid
this is no diagram
```

$$\\begin{aligned} a &= \\undefinedcommand{b} \\end{aligned}$$
";

/// A text longer than a window, with links to its headings and a footnote at its end.
pub(crate) fn with_footnotes(first: &str) -> String {
    let steps: String =
        (1..=14).map(|n| format!("## Step {n}\n\nCheck valve {n}, then wait for the tower.\n\n")).collect();
    format!("{first}.[^wait] See [step 9](#step-9).\n\n{steps}[^wait]: Ten seconds are enough.\n")
}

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

const CLIP_PLACEHOLDER: &str = "https://clip.invalid/clip.mp4";
const PIC_PLACEHOLDER: &str = "https://pic.invalid/site.png";
const BADGE_PLACEHOLDER: &str = "https://pic.invalid/badge.svg";
const BEACON_PLACEHOLDER: &str = "https://pic.invalid/beacon.gif";

const BADGE_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="90" height="20" viewBox="0 0 90 20">
  <clipPath id="r"><rect width="90" height="20" rx="3" fill="#fff"/></clipPath>
  <g clip-path="url(#r)">
    <rect width="37" height="20" fill="#555"/>
    <rect x="37" width="53" height="20" fill="#4c1"/>
  </g>
  <g fill="#fff" text-anchor="middle" font-family="Verdana,Geneva,DejaVu Sans,sans-serif" font-size="11">
    <text x="18.5" y="14">build</text>
    <text x="63.5" y="14">passing</text>
  </g>
</svg>"##;

/// A 32x32 `#0969da` PNG served alongside `clip.mp4` for the landing site issue.
const SITE_PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 32, 0, 0, 0, 32, 8, 2, 0, 0, 0, 252, 24,
    237, 163, 0, 0, 0, 42, 73, 68, 65, 84, 120, 156, 99, 224, 204, 188, 69, 83, 196, 48, 106, 193, 168, 5, 163, 22,
    140, 90, 48, 106, 193, 168, 5, 163, 22, 140, 90, 48, 106, 193, 168, 5, 163, 22, 12, 21, 11, 0, 159, 191, 48, 76,
    137, 54, 242, 157, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

const SITE: &str = r##"Pad markers use `#0969da`, `rgb(26, 127, 55)` and `hsl(0, 70%, 45%)`, while `#nocolor` stays plain text.

The pad clears the treeline by 18 meters[^1] under nominal crosswinds[^wind].

```geojson
{
  "type": "FeatureCollection",
  "features": [
    {
      "type": "Feature",
      "properties": {"name": "Landing area"},
      "geometry": {
        "type": "Polygon",
        "coordinates": [
          [
            [13.385, 52.490],
            [13.400, 52.487],
            [13.415, 52.490],
            [13.420, 52.500],
            [13.415, 52.510],
            [13.400, 52.513],
            [13.385, 52.510],
            [13.380, 52.500],
            [13.385, 52.490]
          ],
          [
            [13.395, 52.497],
            [13.395, 52.503],
            [13.405, 52.503],
            [13.405, 52.497],
            [13.395, 52.497]
          ]
        ]
      }
    },
    {
      "type": "Feature",
      "properties": {"name": "Approach path"},
      "geometry": {
        "type": "LineString",
        "coordinates": [
          [13.375, 52.495],
          [13.390, 52.499],
          [13.400, 52.500],
          [13.412, 52.505]
        ]
      }
    },
    {
      "type": "Feature",
      "properties": {"name": "Pad center", "marker-color": "#cf222e"},
      "geometry": {"type": "Point", "coordinates": [13.400, 52.500]}
    },
    {
      "type": "Feature",
      "properties": {"name": "Range control"},
      "geometry": {"type": "Point", "coordinates": [13.412, 52.505]}
    }
  ]
}
```

```topojson
{
  "type": "Topology",
  "transform": {"scale": [0.001, 0.001], "translate": [13.38, 52.49]},
  "objects": {
    "zones": {
      "type": "GeometryCollection",
      "geometries": [
        {"type": "Polygon", "properties": {"name": "West"}, "arcs": [[0, 1]]},
        {"type": "Polygon", "properties": {"name": "East"}, "arcs": [[2, -2]]}
      ]
    }
  },
  "arcs": [
    [[20, 0], [-20, 0], [0, 20], [20, 0]],
    [[20, 20], [0, -20]],
    [[20, 20], [20, 0], [0, -20], [-20, 0]]
  ]
}
```

```stl
solid beacon
  facet normal 0 0 -1
    outer loop
      vertex 0 0 0
      vertex 0 2 0
      vertex 2 2 0
    endloop
  endfacet
  facet normal 0 0 -1
    outer loop
      vertex 0 0 0
      vertex 2 2 0
      vertex 2 0 0
    endloop
  endfacet
  facet normal 0 -1 0
    outer loop
      vertex 0 0 0
      vertex 2 0 0
      vertex 2 0 1
    endloop
  endfacet
  facet normal 0 -1 0
    outer loop
      vertex 0 0 0
      vertex 2 0 1
      vertex 0 0 1
    endloop
  endfacet
  facet normal 0 1 0
    outer loop
      vertex 2 2 0
      vertex 0 2 0
      vertex 0 2 1
    endloop
  endfacet
  facet normal 0 1 0
    outer loop
      vertex 2 2 0
      vertex 0 2 1
      vertex 2 2 1
    endloop
  endfacet
  facet normal -1 0 0
    outer loop
      vertex 0 2 0
      vertex 0 0 0
      vertex 0 0 1
    endloop
  endfacet
  facet normal -1 0 0
    outer loop
      vertex 0 2 0
      vertex 0 0 1
      vertex 0 2 1
    endloop
  endfacet
  facet normal 1 0 0
    outer loop
      vertex 2 0 0
      vertex 2 2 0
      vertex 2 2 1
    endloop
  endfacet
  facet normal 1 0 0
    outer loop
      vertex 2 0 0
      vertex 2 2 1
      vertex 2 0 1
    endloop
  endfacet
  facet normal 0 -0.8321 0.5547
    outer loop
      vertex 0 0 1
      vertex 2 0 1
      vertex 1 1 2.5
    endloop
  endfacet
  facet normal 0.8321 0 0.5547
    outer loop
      vertex 2 0 1
      vertex 2 2 1
      vertex 1 1 2.5
    endloop
  endfacet
  facet normal 0 0.8321 0.5547
    outer loop
      vertex 2 2 1
      vertex 0 2 1
      vertex 1 1 2.5
    endloop
  endfacet
  facet normal -0.8321 0 0.5547
    outer loop
      vertex 0 2 1
      vertex 0 0 1
      vertex 1 1 2.5
    endloop
  endfacet
endsolid beacon
```

https://clip.invalid/clip.mp4

Reference swatch of the pad marker: ![Pad marker](https://pic.invalid/site.png)

![Build status](https://pic.invalid/badge.svg) ![Beacon](https://pic.invalid/beacon.gif)

[^1]: Surveyed from the north ridge benchmark in April.
[^wind]: Measured at 10 m above ground level; gusts above 12 m/s hold the launch.
"##;

/// An issue of the signed-in user showcasing rich media, maps, 3D, colors and footnotes.
pub(crate) fn landing_site(user: &Value) -> IssueData {
    let created = super::data::days_ago(1);
    let page = "https://github.com/acme/website/issues/10";
    let reactions = super::data::empty_reactions();
    let issue = json!({
        "id": 1000, "node_id": "I_acme_website_10", "number": 10, "title": "Landing site", "state": "open",
        "html_url": page, "user": user, "labels": [], "assignees": [], "milestone": null, "comments": 0,
        "created_at": created, "updated_at": created, "closed_at": null, "body": SITE, "body_html": to_html(SITE),
        "author_association": "MEMBER", "draft": false, "locked": false, "pull_request": null,
        "repository_url": "https://api.github.com/repos/acme/website", "reactions": reactions, "closed_by": null,
    });
    IssueData {
        issue,
        pr: None,
        timeline: vec![],
        review_comments: vec![],
        files: vec![],
        commits: vec![],
        check_runs: json!({"total_count": 0, "check_runs": []}),
        status: json!({"state": "success", "total_count": 0, "statuses": []}),
        extra: None,
    }
}

/// Uploads the demo video and pictures into the fake server and puts their real addresses into issue 10.
pub(crate) fn attach_media(gh: &FakeGitHub, state: &mut DemoState) {
    let clip = gh.add_asset("clip.mp4", include_bytes!("clip.mp4").to_vec());
    let pic = gh.add_asset("site.png", SITE_PNG.to_vec());
    let badge = gh.add_asset("badge.svg", BADGE_SVG.as_bytes().to_vec());
    let beacon = gh.add_asset("beacon.gif", include_bytes!("beacon.gif").to_vec());
    if let Some(d) = state.issues.get_mut(&("acme/website".into(), 10)) {
        let body = SITE
            .replace(CLIP_PLACEHOLDER, &clip)
            .replace(PIC_PLACEHOLDER, &pic)
            .replace(BADGE_PLACEHOLDER, &badge)
            .replace(BEACON_PLACEHOLDER, &beacon);
        d.issue["body_html"] = json!(to_html(&body));
        d.issue["body"] = json!(body);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn landing_site_renders_all_sections_and_serves_media() {
        let gh = crate::demo::start_on(0);
        let a: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).proxy(None).build().into();
        let mut r = a
            .get(format!("{}/repos/acme/website/issues/10", gh.url()))
            .header("Authorization", "Bearer demo-1")
            .call()
            .unwrap();
        assert_eq!(r.status(), 200);
        let issue: Value = serde_json::from_str(&r.body_mut().read_to_string().unwrap()).unwrap();
        assert_eq!(issue["title"], "Landing site");
        assert_eq!(issue["user"]["login"], "mona-dev");
        let body = issue["body"].as_str().unwrap();
        let html = issue["body_html"].as_str().unwrap();

        let clip_url = format!("{}/user-attachments/assets/demo-1/clip.mp4", gh.url());
        let pic_url = format!("{}/user-attachments/assets/demo-2/site.png", gh.url());
        let badge_url = format!("{}/user-attachments/assets/demo-3/badge.svg", gh.url());
        let beacon_url = format!("{}/user-attachments/assets/demo-4/beacon.gif", gh.url());
        assert!(body.contains(&clip_url));
        assert!(body.contains(&pic_url));
        assert!(body.contains(&badge_url));
        assert!(body.contains(&beacon_url));

        let ordered = [
            "<code>#0969da</code>",
            "<code>rgb(26, 127, 55)</code>",
            "<code>hsl(0, 70%, 45%)</code>",
            "<code>#nocolor</code>",
            "<sup><a href=\"#user-content-fn-1-abc\" id=\"user-content-fnref-1-abc\" data-footnote-ref aria-describedby=\"footnote-label\">1</a></sup>",
            "<sup><a href=\"#user-content-fn-wind-abc\" id=\"user-content-fnref-wind-abc\" data-footnote-ref aria-describedby=\"footnote-label\">2</a></sup>",
            "<section class=\"js-render-needs-enrichment render-needs-enrichment\" data-type=\"geojson\"><div><pre lang=\"geojson\">",
            "<section class=\"js-render-needs-enrichment render-needs-enrichment\" data-type=\"topojson\"><div><pre lang=\"topojson\">",
            "<section class=\"js-render-needs-enrichment render-needs-enrichment\" data-type=\"stl\"><div><pre lang=\"stl\">",
            &format!(
                "<details open class=\"details-reset border rounded-2\"><summary>clip.mp4</summary><video src=\"{clip_url}\" controls muted class=\"d-block rounded-bottom-2\"></video></details>"
            ),
            &format!("<img src=\"{pic_url}\" alt=\"Pad marker\""),
            &format!("<img src=\"{badge_url}\" alt=\"Build status\""),
            &format!("<img src=\"{beacon_url}\" alt=\"Beacon\""),
            "<section data-footnotes class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2><ol><li id=\"user-content-fn-1-abc\"><p>",
        ];
        let mut last = 0;
        for needle in ordered {
            let pos = html.find(needle).unwrap_or_else(|| panic!("missing {needle}"));
            assert!(pos >= last, "out of order: {needle}");
            last = pos;
        }
        assert!(
            html.contains("data-footnote-backref class=\"data-footnote-backref\"><g-emoji>↩</g-emoji></a></p></li>")
        );

        let mut clip_resp = a.get(&clip_url).header("Range", "bytes=0-15").call().unwrap();
        assert_eq!(clip_resp.status(), 206);
        assert_eq!(clip_resp.headers().get("Content-Type").unwrap(), "video/mp4");
        assert_eq!(clip_resp.body_mut().read_to_vec().unwrap().len(), 16);

        let mut pic_resp = a.get(&pic_url).call().unwrap();
        assert_eq!(pic_resp.status(), 200);
        assert_eq!(&pic_resp.body_mut().read_to_vec().unwrap()[..4], b"\x89PNG");

        let mut badge_resp = a.get(&badge_url).call().unwrap();
        assert_eq!(badge_resp.status(), 200);
        let badge_body = badge_resp.body_mut().read_to_string().unwrap();
        assert!(badge_body.starts_with("<svg") && badge_body.contains("passing"));

        let mut beacon_resp = a.get(&beacon_url).call().unwrap();
        assert_eq!(beacon_resp.status(), 200);
        assert_eq!(&beacon_resp.body_mut().read_to_vec().unwrap()[..6], b"GIF89a");
    }
}
