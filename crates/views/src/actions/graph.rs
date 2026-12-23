//! The jobs of a run as boxes, with lines to those that wait for them.

use github::{
    actions::Job,
    run_graph::{Entry, Graph, Stage},
};
use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Octicon, color, octicon, time};

use super::{look, seconds};
use crate::bits::hstack;

const WIDTH: f32 = 264.;
const COLUMN_GAP: f32 = 48.;
const STAGE_GAP: f32 = 16.;
const PADDING: f32 = 8.;
const TITLE: f32 = 32.;
const ROW: f32 = 32.;
/// Jobs of a stage that are drawn. A matrix can have 256, and all are in the list of jobs.
const MOST: usize = 10;

fn height(stage: &Stage) -> f32 {
    let rows = stage.entries.len().min(MOST) + usize::from(stage.entries.len() > MOST);
    // The border counts too.
    PADDING * 2. + 2. + rows as f32 * ROW + if stage.title.is_some() { TITLE } else { 0. }
}

/// Where the top left corner of each stage goes, and how much room all need.
fn places(graph: &Graph) -> (Vec<(f32, f32)>, (f32, f32)) {
    let mut below = vec![0.; graph.columns()];
    let mut places = vec![];
    for stage in &graph.stages {
        let top = below[stage.column];
        places.push((stage.column as f32 * (WIDTH + COLUMN_GAP), top));
        below[stage.column] = top + height(stage) + STAGE_GAP;
    }
    let tall = below.iter().copied().fold(0., f32::max) - STAGE_GAP;
    let wide = below.len() as f32 * (WIDTH + COLUMN_GAP) - COLUMN_GAP;
    (places, (wide.max(0.), tall.max(0.)))
}

/// Where a line runs that passes whole columns: below their boxes, so that it doesn't seem to end there.
fn lane(graph: &Graph, places: &[(f32, f32)], from: usize, to: usize) -> Option<f32> {
    let between = graph.stages[from].column + 1..graph.stages[to].column;
    let bottoms = graph.stages.iter().zip(places).filter(|(s, _)| between.contains(&s.column));
    let lowest = bottoms.map(|(s, place)| place.1 + height(s)).fold(0., f32::max);
    (!between.is_empty()).then(|| (lowest + STAGE_GAP / 2.).max(places[from].1 + height(&graph.stages[from]) / 2.))
}

/// Draws the graph. `open` runs with a job's id when it's clicked.
pub fn draw(graph: &Graph, jobs: &[Job], open: impl Fn(u64, &mut App) + Clone + 'static, cx: &App) -> AnyElement {
    let p = cx.palette();
    let (places, (wide, tall)) = places(graph);
    let line = color(p.border_default);
    let ends: Vec<_> = graph
        .lines
        .iter()
        .map(|&(from, to)| {
            let middle = |i: usize| places[i].1 + height(&graph.stages[i]) / 2.;
            ((places[from].0 + WIDTH, middle(from)), lane(graph, &places, from, to), (places[to].0, middle(to)))
        })
        .collect();
    // A lane can be lower than every box.
    let tall = ends.iter().filter_map(|(_, lane, _)| *lane).fold(tall, f32::max);
    let lines = canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let at = |(x, y): (f32, f32)| bounds.origin + point(px(x), px(y));
            for (from, lane, to) in &ends {
                let mut path = PathBuilder::stroke(px(2.));
                path.move_to(at(*from));
                let mut curve = |a: (f32, f32), b: (f32, f32)| {
                    let half = (a.0 + b.0) / 2.;
                    path.cubic_bezier_to(at(b), at((half, a.1)), at((half, b.1)));
                };
                match *lane {
                    None => curve(*from, *to),
                    Some(lane) => {
                        let (first, last) = ((from.0 + COLUMN_GAP, lane), (to.0 - COLUMN_GAP, lane));
                        curve(*from, first);
                        curve(first, last);
                        curve(last, *to);
                    }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, line);
                }
            }
        },
    )
    .absolute()
    .inset_0();
    let row = |stage: usize, at: usize, entry: &Entry| {
        let base = hstack(8.).id(("graph-job", stage * 1000 + at)).h(px(ROW)).px(px(8.)).rounded(px(6.));
        match entry {
            Entry::Missing(name) => base
                .text_color(color(p.fg_muted))
                .child(octicon(Octicon::Circle, p.fg_muted))
                .child(div().flex_1().min_w_0().truncate().child(name.clone())),
            Entry::Job(i, name) => {
                let Some(job) = jobs.get(*i) else { return base };
                let (icon, tint, state) = look(&job.status, job.conclusion.as_deref(), p);
                let took = seconds(job.started_at.as_deref(), job.completed_at.as_deref(), job.is_done())
                    .filter(|_| job.status != "queued" && job.conclusion.as_deref() != Some("skipped"));
                let (id, open) = (job.id, open.clone());
                base.role(Role::Link)
                    .aria_label(format!("{}: {state}", job.name))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                    .on_click(move |_, _, cx| open(id, cx))
                    .child(octicon(icon, tint))
                    .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                    .children(took.map(|s| {
                        div().flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).child(time::took(s))
                    }))
            }
        }
    };
    let boxes = graph.stages.iter().enumerate().map(|(n, stage)| {
        let (left, top) = places[n];
        let more = stage.entries.len().saturating_sub(MOST);
        div()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(WIDTH))
            .h(px(height(stage)))
            .p(px(PADDING))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .bg(color(p.bg_default))
            .children(stage.title.clone().map(|title| {
                let words = div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(title);
                hstack(8.).h(px(TITLE)).px(px(8.)).text_size(px(12.)).child(words)
            }))
            .children(stage.entries.iter().take(MOST).enumerate().map(|(i, entry)| row(n, i, entry)))
            .when(more > 0, |d| {
                let words = format!("{more} more in the list of jobs");
                d.child(hstack(0.).h(px(ROW)).px(px(8.)).text_color(color(p.fg_muted)).child(words))
            })
    });
    div()
        .id("run-graph")
        .flex_none()
        .overflow_x_scroll()
        .restrict_scroll_to_axis()
        .rounded(px(6.))
        .border_1()
        .border_color(color(p.border_default))
        .bg(color(p.bg_muted))
        .p(px(24.))
        .child(div().relative().w(px(wide)).h(px(tall)).child(lines).children(boxes))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn boxes_never_overlap() {
        let stage = |title: bool, column: usize, jobs: usize| Stage {
            title: title.then(|| "Matrix".into()),
            column,
            entries: (0..jobs).map(|i| Entry::Job(i, String::new())).collect(),
        };
        let graph = Graph { stages: vec![stage(false, 0, 2), stage(true, 0, 40), stage(false, 1, 1)], lines: vec![] };
        let (places, (wide, tall)) = places(&graph);
        assert_eq!(places[0], (0., 0.));
        assert_eq!(places[1].1, height(&graph.stages[0]) + STAGE_GAP);
        assert!(places[2].0 >= WIDTH && places[2].1 == 0.);
        assert_eq!((wide, tall), (WIDTH * 2. + COLUMN_GAP, places[1].1 + height(&graph.stages[1])));
        // A line past the second column runs below its boxes.
        let mut long = graph.clone();
        long.stages.push(stage(false, 2, 1));
        let (all, _) = super::places(&long);
        assert_eq!(lane(&long, &all, 0, 2), None);
        assert!(lane(&long, &all, 0, 3).unwrap() > all[2].1 + height(&long.stages[2]));
        // A big matrix is cut.
        assert_eq!(height(&graph.stages[1]), height(&stage(true, 0, 11)));
        assert_eq!(super::places(&Graph::default()).1, (0., 0.));
    }
}
