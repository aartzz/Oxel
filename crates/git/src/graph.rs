use crate::history::Commit;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub from: usize,
    pub to: usize,
    pub color: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphRow {
    pub lane: usize,
    pub lanes: Vec<Line>,
}

/// Computes lane positions and connecting lines for a commit history graph.
/// Branch lines keep a stable color as they descend through first-parent links.
pub fn graph(commits: &[Commit]) -> Vec<GraphRow> {
    graph_following(commits, |_| true)
}

/// Where `follows` is false, only the first parent gets a line, so that none runs to a commit that isn't listed.
pub fn graph_following(commits: &[Commit], follows: impl Fn(&Commit) -> bool) -> Vec<GraphRow> {
    let mut active: Vec<Option<(&str, usize)>> = Vec::new();
    let mut next_color: usize = 0;
    let mut rows = Vec::with_capacity(commits.len());

    for commit in commits {
        let mut commit_lane = None;
        let mut row_lines = Vec::with_capacity(active.len() + commit.parents.len());
        for (idx, slot) in active.iter_mut().enumerate() {
            let Some((oid, color)) = *slot else { continue };
            if oid == commit.oid {
                *slot = None;
                if let Some((to, _)) = commit_lane {
                    row_lines.push(Line { from: idx, to, color });
                } else {
                    commit_lane = Some((idx, color));
                }
            } else {
                row_lines.push(Line { from: idx, to: idx, color });
            }
        }
        let (commit_lane, commit_color) = commit_lane.unwrap_or_else(|| {
            let color = next_color;
            next_color += 1;
            (alloc_slot(&mut active), color)
        });

        let count = if follows(commit) { commit.parents.len() } else { 1 };
        for (p_idx, parent_oid) in commit.parents.iter().take(count).enumerate() {
            if let Some(existing) = active.iter().position(|slot| matches!(slot, Some((oid, _)) if *oid == parent_oid))
            {
                if p_idx == 0 && existing > commit_lane {
                    for line in &mut row_lines {
                        if line.to == existing {
                            line.to = commit_lane;
                        }
                    }
                    active[existing] = None;
                    active[commit_lane] = Some((parent_oid.as_str(), commit_color));
                    row_lines.push(Line { from: commit_lane, to: commit_lane, color: commit_color });
                } else {
                    let color = if p_idx == 0 {
                        commit_color
                    } else {
                        active[existing].as_ref().map(|(_, c)| *c).unwrap_or(commit_color)
                    };
                    row_lines.push(Line { from: commit_lane, to: existing, color });
                }
            } else if p_idx == 0 {
                active[commit_lane] = Some((parent_oid.as_str(), commit_color));
                row_lines.push(Line { from: commit_lane, to: commit_lane, color: commit_color });
            } else {
                let color = next_color;
                next_color += 1;
                let target = alloc_slot(&mut active);
                active[target] = Some((parent_oid.as_str(), color));
                row_lines.push(Line { from: commit_lane, to: target, color });
            }
        }

        while matches!(active.last(), Some(None)) {
            active.pop();
        }
        rows.push(GraphRow { lane: commit_lane, lanes: row_lines });
    }

    rows
}

fn alloc_slot(lanes: &mut Vec<Option<(&str, usize)>>) -> usize {
    if let Some(empty) = lanes.iter().position(Option::is_none) {
        empty
    } else {
        lanes.push(None);
        lanes.len() - 1
    }
}
