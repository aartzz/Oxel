//! Mermaid diagrams, drawn as SVG. Nothing in a diagram is run or loaded.

use std::time::Duration;

use merman::{
    MermaidEngine, OperationControl, RenderOutput, RenderRequest, Renderer, SourcePresentationConfig, SvgEnvironment,
    SvgRequest,
    svg::{RenderResourcePolicy, SvgPipeline},
};

/// The most source that is worth drawing.
pub const LONGEST: usize = 50 << 10;

/// Draws a diagram in Mermaid's own light or dark colors, as github.com does.
pub fn draw(source: &str, dark: bool, limit: Duration) -> Result<String, String> {
    if source.len() > LONGEST {
        return Err("it is too long".into());
    }
    let config = SourcePresentationConfig::from_value(serde_json::json!({
        "theme": if dark { "dark" } else { "default" },
        "fontFamily": "Arial",
        "themeVariables": { "fontFamily": "Arial" },
    }));
    let request = SvgRequest {
        environment: SvgEnvironment::deterministic().with_resource_policy(RenderResourcePolicy::interactive()),
        pipeline: Some(SvgPipeline::resvg_safe()),
        ..SvgRequest::default()
    };
    let control = OperationControl::new().with_deadline(limit);
    let renderer = Renderer::new().with_presentation_engine(MermaidEngine::new().with_site_config(config));
    match renderer.render(RenderRequest::svg(source, control, request)) {
        Ok(RenderOutput::Svg(Some(svg))) => Ok(svg.into_parts().0),
        Ok(_) => Err("it is no kind of diagram that Oxel knows".into()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: Duration = Duration::from_secs(20);

    #[test]
    fn the_usual_diagrams_are_drawn() {
        for (source, word) in [
            ("flowchart LR\n  A[Fuel] --> B{Fine?}\n  B -->|Yes| C((Launch))", "Launch"),
            ("sequenceDiagram\n  Crew->>Tower: Ready\n  Tower-->>Crew: Go", "Ready"),
            ("classDiagram\n  Animal <|-- Duck\n  Duck : +swim()", "Duck"),
            ("stateDiagram-v2\n  [*] --> Still\n  Still --> Moving", "Moving"),
            ("gantt\n  dateFormat YYYY-MM-DD\n  section Work\n  Build :a, 2026-01-01, 3d", "Build"),
            ("gitGraph\n  commit id: \"Pad\"\n  branch tests\n  commit\n  checkout main\n  merge tests", "Pad"),
            ("mindmap\n  root((Rocket))\n    Fuel\n      Tank\n    Crew", "Tank"),
            ("journey\n  title Launch day\n  section Dawn\n    Wake up: 3: Crew\n    Fly: 5: Crew, Tower", "Wake"),
            ("timeline\n  title Rockets\n  2024 : Paper\n  2026 : Steel : Orbit", "Orbit"),
            ("pie\n  \"Rust\" : 80\n  \"Shell\" : 20", "Rust"),
        ] {
            for dark in [false, true] {
                let svg = draw(source, dark, LIMIT).unwrap();
                assert!(svg.contains("<svg") && svg.contains(word), "{source}");
                assert!(!svg.contains("<script") && !svg.contains("<foreignObject"), "{source}");
            }
        }
    }

    #[test]
    fn what_cannot_be_drawn_says_why() {
        for source in ["", "this is no diagram", "flowchart LR\n  A[never closed --> B"] {
            assert!(!draw(source, false, LIMIT).unwrap_err().is_empty(), "{source}");
        }
        let long = format!("flowchart LR\n{}", "  A --> B\n".repeat(9000));
        assert!(draw(&long, false, LIMIT).is_err());
        let deep = format!("flowchart LR\n{}", "subgraph a\n".repeat(4000));
        assert!(draw(&deep, false, LIMIT).is_err());
    }
}
