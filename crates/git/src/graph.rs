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
    let mut active: Vec<Option<(String, usize)>> = Vec::new();
    let mut next_color: usize = 0;
    let mut rows = Vec::with_capacity(commits.len());

    for commit in commits {
        // Find the leftmost active lane expecting this commit, or allocate a new one.
        let (commit_lane, commit_color) =
            match active.iter().position(|slot| matches!(slot, Some((oid, _)) if oid == &commit.oid)) {
                Some(idx) => {
                    let color = active[idx].as_ref().map(|(_, c)| *c).unwrap_or(0);
                    (idx, color)
                }
                None => {
                    let color = next_color;
                    next_color += 1;
                    let idx = alloc_slot(&mut active);
                    active[idx] = Some((commit.oid.clone(), color));
                    (idx, color)
                }
            };

        let mut row_lines = Vec::new();
        let mut next_active: Vec<Option<(String, usize)>> = vec![None; active.len()];

        // Carry pass-through lanes and converge duplicate lanes pointing to this commit.
        for (idx, slot) in active.iter().enumerate() {
            let Some((oid, color)) = slot else {
                continue;
            };
            if idx == commit_lane {
                continue;
            }
            if oid == &commit.oid {
                row_lines.push(Line { from: idx, to: commit_lane, color: *color });
            } else {
                next_active[idx] = Some((oid.clone(), *color));
                row_lines.push(Line { from: idx, to: idx, color: *color });
            }
        }

        // Route this commit's parents into `next_active`.
        for (p_idx, parent_oid) in commit.parents.iter().enumerate() {
            if let Some(existing) =
                next_active.iter().position(|slot| matches!(slot, Some((oid, _)) if oid == parent_oid))
            {
                if p_idx == 0 && existing > commit_lane {
                    for line in &mut row_lines {
                        if line.to == existing {
                            line.to = commit_lane;
                        }
                    }
                    next_active[existing] = None;
                    if commit_lane >= next_active.len() {
                        next_active.resize(commit_lane + 1, None);
                    }
                    next_active[commit_lane] = Some((parent_oid.clone(), commit_color));
                    row_lines.push(Line { from: commit_lane, to: commit_lane, color: commit_color });
                } else {
                    let color = if p_idx == 0 {
                        commit_color
                    } else {
                        next_active[existing].as_ref().map(|(_, c)| *c).unwrap_or(commit_color)
                    };
                    row_lines.push(Line { from: commit_lane, to: existing, color });
                }
            } else if p_idx == 0 {
                if commit_lane >= next_active.len() {
                    next_active.resize(commit_lane + 1, None);
                }
                next_active[commit_lane] = Some((parent_oid.clone(), commit_color));
                row_lines.push(Line { from: commit_lane, to: commit_lane, color: commit_color });
            } else {
                let color = next_color;
                next_color += 1;
                let target = alloc_slot(&mut next_active);
                next_active[target] = Some((parent_oid.clone(), color));
                row_lines.push(Line { from: commit_lane, to: target, color });
            }
        }

        while matches!(next_active.last(), Some(None)) {
            next_active.pop();
        }
        active = next_active;
        rows.push(GraphRow { lane: commit_lane, lanes: row_lines });
    }

    rows
}

fn alloc_slot(lanes: &mut Vec<Option<(String, usize)>>) -> usize {
    if let Some(empty) = lanes.iter().position(Option::is_none) {
        empty
    } else {
        lanes.push(None);
        lanes.len() - 1
    }
}
