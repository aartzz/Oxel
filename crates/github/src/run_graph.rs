//! How the jobs of a run hang together. GitHub's API doesn't say it, so it's read from `needs:` in
//! the workflow file and matched with the jobs by their names.

use serde_json::Value;

/// A job as the workflow file has it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Planned {
    pub id: String,
    pub name: String,
    pub needs: Vec<String>,
    pub matrix: bool,
    /// The workflow it calls, with jobs of its own.
    pub calls: Option<String>,
}

/// The jobs of a workflow file, in the file's order if the parser kept it.
pub fn planned(file: &Value) -> Vec<Planned> {
    let words = |v: &Value| match v {
        Value::String(one) => vec![one.clone()],
        Value::Array(all) => all.iter().filter_map(Value::as_str).map(String::from).collect(),
        _ => vec![],
    };
    let job = |(id, job): (&String, &Value)| Planned {
        id: id.clone(),
        name: job["name"].as_str().unwrap_or(id).to_string(),
        needs: words(&job["needs"]),
        matrix: !job["strategy"]["matrix"].is_null(),
        calls: job["uses"].as_str().map(String::from),
    };
    file["jobs"].as_object().into_iter().flatten().map(job).collect()
}

/// Jobs drawn in one box.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Stage {
    /// Set for a matrix and for a called workflow.
    pub title: Option<String>,
    /// How far from the start, counted from 0.
    pub column: usize,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// A job of the run, by its place in the list, and what to call it here.
    Job(usize, String),
    /// A job that hasn't shown up in the run yet.
    Missing(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Graph {
    pub stages: Vec<Stage>,
    /// From one stage to the one that waits for it.
    pub lines: Vec<(usize, usize)>,
}

impl Graph {
    pub fn columns(&self) -> usize {
        self.stages.iter().map(|s| s.column + 1).max().unwrap_or(0)
    }
}

/// Whether `text` is what became of `name`, which can hold expressions such as `${{ matrix.os }}`.
fn fits(name: &str, text: &str) -> bool {
    let (mut rest, mut left, mut first) = (text, name, true);
    loop {
        let (fixed, more) = match left.split_once("${{") {
            Some((fixed, more)) => (fixed, Some(more.split_once("}}").map_or("", |(_, after)| after))),
            None => (left, None),
        };
        rest = match (first, more) {
            (true, None) => return rest == fixed,
            (true, _) => match rest.strip_prefix(fixed) {
                Some(rest) => rest,
                None => return false,
            },
            (false, None) => return rest.ends_with(fixed),
            (false, _) => match rest.find(fixed) {
                Some(at) => &rest[at + fixed.len()..],
                None => return false,
            },
        };
        first = false;
        left = more.unwrap_or_default();
    }
}

/// The words for a job inside its box, if the job came from this entry of the file.
/// A matrix adds ` (macos, 1.90)` to the name, a called workflow puts its caller in front: `a / b`.
fn belongs(plan: &Planned, job: &str) -> Option<String> {
    let own = |text: &str| {
        let bare = text.strip_suffix(')').and_then(|t| t.rfind(" (").map(|at| &t[..at]));
        fits(&plan.name, text) || (plan.matrix && bare.is_some_and(|bare| fits(&plan.name, bare)))
    };
    if plan.calls.is_none() {
        if !own(job) {
            return None;
        }
        // The box says the name already, so only `macos, 1.90` is left.
        let values = job.strip_suffix(')').and_then(|t| t.rfind(" (").map(|at| &t[at + 2..]));
        let short = values.filter(|_| plan.matrix && !fits(&plan.name, job));
        return Some(short.unwrap_or(job).to_string());
    }
    // The name itself may hold a slash.
    for (at, _) in job.match_indices(" / ") {
        if own(&job[..at]) {
            let inner = &job[at + 3..];
            return Some(if plan.matrix { job.to_string() } else { inner.to_string() });
        }
    }
    // A called workflow that was skipped is a single job.
    own(job).then(|| job.to_string())
}

/// How many steps each job is from the start. Jobs that wait for each other end up at 0.
fn columns(needs: &[Vec<usize>]) -> Vec<usize> {
    let mut columns = vec![0; needs.len()];
    // Every round settles at least one more job, unless they go round in circles.
    for _ in 0..needs.len() {
        let next: Vec<_> = needs.iter().map(|n| n.iter().map(|&i| columns[i] + 1).max().unwrap_or(0)).collect();
        if next == columns {
            return columns;
        }
        columns = next;
    }
    vec![0; needs.len()]
}

/// Whether `from` leads to `to` over at least one other job.
fn detour(needs: &[Vec<usize>], from: usize, to: usize) -> bool {
    let mut todo: Vec<usize> = needs[to].iter().copied().filter(|&n| n != from).collect();
    let mut seen = vec![false; needs.len()];
    while let Some(at) = todo.pop() {
        if at == from {
            return true;
        }
        if !std::mem::replace(&mut seen[at], true) {
            todo.extend(&needs[at]);
        }
    }
    false
}

/// Lays out a run. `jobs` are the names of its jobs, in the order of the list.
pub fn layout(plan: &[Planned], jobs: &[String]) -> Graph {
    let place = |id: &String| plan.iter().position(|p| p.id == *id);
    let needs: Vec<Vec<usize>> = plan.iter().map(|p| p.needs.iter().filter_map(place).collect()).collect();
    let columns = columns(&needs);
    let mut entries: Vec<Vec<Entry>> = vec![vec![]; plan.len()];
    let mut strangers = vec![];
    for (i, job) in jobs.iter().enumerate() {
        // An exact name goes before one with a hole in it.
        let exact = plan.iter().position(|p| p.calls.is_none() && p.name == *job);
        let found = exact.or_else(|| plan.iter().position(|p| belongs(p, job).is_some()));
        match found {
            Some(at) => entries[at].push(Entry::Job(i, belongs(&plan[at], job).unwrap_or_else(|| job.clone()))),
            None => strangers.push(Entry::Job(i, job.clone())),
        }
    }
    let mut waits_for: Vec<Vec<usize>> = needs
        .iter()
        .enumerate()
        .map(|(to, from)| from.iter().copied().filter(|&from| !detour(&needs, from, to)).collect())
        .collect();
    for list in &mut waits_for {
        list.sort_unstable();
        list.dedup();
    }
    let followers = |of: usize| (0..plan.len()).filter(|&i| waits_for[i].contains(&of)).collect::<Vec<_>>();
    let mut graph = Graph::default();
    // Which stage each job of the file went to, and the jobs that stand for the stages.
    let (mut stage_of, mut heads): (Vec<usize>, Vec<usize>) = (vec![], vec![]);
    for (i, p) in plan.iter().enumerate() {
        let mut own = std::mem::take(&mut entries[i]);
        let grouped = p.matrix || p.calls.is_some();
        if own.is_empty() {
            own.push(Entry::Missing(p.name.clone()));
        }
        // Plain jobs that wait for the same and are waited for by the same share a box.
        let same = (!grouped).then(|| {
            heads.iter().position(|&h| {
                graph.stages[stage_of[h]].title.is_none()
                    && columns[h] == columns[i]
                    && waits_for[h] == waits_for[i]
                    && followers(h) == followers(i)
            })
        });
        if let Some(Some(at)) = same {
            graph.stages[at].entries.extend(own);
            stage_of.push(at);
            continue;
        }
        let title = grouped.then(|| if p.matrix { format!("Matrix: {}", p.name) } else { p.name.clone() });
        stage_of.push(graph.stages.len());
        heads.push(i);
        graph.stages.push(Stage { title, column: columns[i], entries: own });
    }
    for (to, from) in waits_for.iter().enumerate() {
        graph.lines.extend(from.iter().map(|&from| (stage_of[from], stage_of[to])));
    }
    graph.lines.sort_unstable();
    graph.lines.dedup();
    // The file is about other jobs, so its picture would be wrong.
    if !jobs.is_empty() && strangers.len() == jobs.len() {
        return Graph::default();
    }
    if !strangers.is_empty() {
        graph.stages.push(Stage { title: None, column: 0, entries: strangers });
    }
    graph
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_string()).collect()
    }

    fn stage<'a>(graph: &'a Graph, job: &str) -> (usize, &'a Stage) {
        let has = |s: &Stage| {
            s.entries.iter().any(|e| match e {
                Entry::Job(_, name) | Entry::Missing(name) => name == job,
            })
        };
        graph.stages.iter().enumerate().find(|(_, s)| has(s)).unwrap()
    }

    #[test]
    fn a_chain_becomes_columns_without_shortcuts() {
        let plan = planned(&json!({ "jobs": {
            "build": {}, "test": { "needs": "build" }, "ship": { "needs": ["build", "test"] }
        }}));
        let graph = layout(&plan, &names(&["build", "test", "ship"]));
        assert_eq!(graph.columns(), 3);
        let at = |job| stage(&graph, job).0;
        let mut lines = vec![(at("build"), at("test")), (at("test"), at("ship"))];
        lines.sort_unstable();
        assert_eq!(graph.lines, lines);
    }

    #[test]
    fn jobs_with_the_same_neighbours_share_a_box() {
        let plan = planned(&json!({ "jobs": {
            "fmt": {}, "lint": {}, "docs": {}, "test": { "needs": ["fmt", "lint"] }
        }}));
        let graph = layout(&plan, &names(&["fmt", "lint", "docs", "test"]));
        assert_eq!(stage(&graph, "fmt").0, stage(&graph, "lint").0);
        assert_ne!(stage(&graph, "fmt").0, stage(&graph, "docs").0);
        assert_eq!(graph.lines.len(), 1);
    }

    #[test]
    fn a_matrix_and_a_called_workflow_have_a_box_of_their_own() {
        let plan = planned(&json!({ "jobs": {
            "test": { "name": "Test on ${{ matrix.os }}", "strategy": { "matrix": { "os": [1, 2] } } },
            "unit": { "strategy": { "matrix": { "os": [1, 2] } } },
            "sign": { "uses": "./.github/workflows/sign.yml", "needs": ["test", "unit"] },
        }}));
        let jobs = names(&["Test on macos", "Test on linux", "unit (macos, 1)", "sign / mac", "sign / all / linux"]);
        let graph = layout(&plan, &jobs);
        let test = stage(&graph, "Test on linux").1;
        assert_eq!((test.title.as_deref(), test.entries.len()), (Some("Matrix: Test on ${{ matrix.os }}"), 2));
        assert_eq!(stage(&graph, "macos, 1").1.title.as_deref(), Some("Matrix: unit"));
        let sign = stage(&graph, "all / linux").1;
        assert_eq!((sign.title.as_deref(), sign.column), (Some("sign"), 1));
        assert_eq!(sign.entries, [Entry::Job(3, "mac".into()), Entry::Job(4, "all / linux".into())]);
        assert_eq!(graph.lines.len(), 2);
    }

    #[test]
    fn odd_files_still_show_every_job() {
        // Jobs that wait for each other, for one that isn't there, and a job the file doesn't have.
        let plan = planned(&json!({ "jobs": {
            "a": { "needs": "b" }, "b": { "needs": "a" }, "c": { "needs": "gone" }, "late": { "needs": "c" }
        }}));
        let graph = layout(&plan, &names(&["a", "b", "c", "other"]));
        for job in ["a", "b", "c", "other"] {
            assert!(matches!(stage(&graph, job).1.entries[0], Entry::Job(..)));
        }
        assert_eq!(stage(&graph, "late").1.entries, [Entry::Missing("late".into())]);
        assert_eq!(layout(&plan, &names(&["x", "y"])), Graph::default());
        assert!(planned(&json!({ "jobs": null })).is_empty() && planned(&json!("text")).is_empty());
    }

    #[test]
    fn names_with_expressions_match_what_became_of_them() {
        assert!(fits("Build ${{ matrix.os }} now", "Build linux now"));
        assert!(fits("${{ a }} on ${{ b }}", "x on y"));
        assert!(!fits("Build ${{ matrix.os }}", "Test linux"));
        assert!(!fits("Build", "Build all"));
    }
}
