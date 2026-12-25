//! Pure decision engine inferring merge order, conflicts, and next steps.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::graph::{GraphNode, GraphSnapshot};
use crate::plan::NodeStatus;

/// Priority classification mirroring the legacy `graft-explain` contract.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NextActionKind {
    Recommended,
    Waiting,
    Optional,
}

/// One actionable suggestion for a human or AI agent.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct NextAction {
    pub kind: NextActionKind,
    pub target: String,
    pub action: String,
    pub command_hint: String,
    pub reason: String,
}

/// Conflict pair with suggested serial ordering.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ConflictPair {
    pub a: String,
    pub b: String,
    pub files: Vec<String>,
    pub recommended_first: String,
    pub reason: String,
}

/// Structured output returned by `graft next` and embedded in `graph.json`.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct NextReport {
    pub ready_zero_conflict: Vec<String>,
    pub ready_with_peer_conflict: Vec<String>,
    pub needs_rebase: Vec<String>,
    pub blocked_by_deps: Vec<String>,
    pub unlocked_plans: Vec<String>,
    pub conflict_pairs: Vec<ConflictPair>,
    pub actions: Vec<NextAction>,
}

/// Compute actionable recommendations purely from a [`GraphSnapshot`].
pub fn compute_next_actions(snapshot: &GraphSnapshot) -> NextReport {
    let nodes_by_id: BTreeMap<&str, &GraphNode> =
        snapshot.nodes.iter().map(|n| (n.id.as_str(), n)).collect();

    let downstream_count: BTreeMap<&str, usize> = {
        let mut counts = BTreeMap::new();
        for node in &snapshot.nodes {
            for dep in &node.deps {
                *counts.entry(dep.as_str()).or_insert(0) += 1;
            }
        }
        counts
    };

    let active_ids: BTreeSet<&str> = snapshot
        .nodes
        .iter()
        .filter(|n| n.status.is_active_git_candidate() && !n.merged_into_base)
        .map(|n| n.id.as_str())
        .collect();

    let mut active_conflicts: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut conflict_pairs = Vec::new();
    for ov in &snapshot.overlaps {
        if !ov.conflict {
            continue;
        }
        if active_ids.contains(ov.a.as_str()) && active_ids.contains(ov.b.as_str()) {
            active_conflicts
                .entry(ov.a.as_str())
                .or_default()
                .push(ov.b.as_str());
            active_conflicts
                .entry(ov.b.as_str())
                .or_default()
                .push(ov.a.as_str());

            let (first, reason) = pick_serial_first(&ov.a, &ov.b, &nodes_by_id, &downstream_count);
            conflict_pairs.push(ConflictPair {
                a: ov.a.clone(),
                b: ov.b.clone(),
                files: if ov.conflict_files.is_empty() {
                    ov.files.clone()
                } else {
                    ov.conflict_files.clone()
                },
                recommended_first: first,
                reason,
            });
        }
    }

    let mut ready_zero_conflict = Vec::new();
    let mut ready_with_peer_conflict = Vec::new();
    let mut needs_rebase = Vec::new();
    let mut blocked_by_deps = Vec::new();
    let mut unlocked_plans = Vec::new();
    let mut actions = Vec::new();

    for node in &snapshot.nodes {
        let open_deps: Vec<&str> = node
            .deps
            .iter()
            .filter(|dep| {
                nodes_by_id
                    .get(dep.as_str())
                    .is_none_or(|d| !d.status.is_merged() && !d.merged_into_base)
            })
            .map(String::as_str)
            .collect();

        match node.status {
            NodeStatus::Merged | NodeStatus::Preview => continue,
            NodeStatus::Plan => {
                if open_deps.is_empty() {
                    unlocked_plans.push(node.id.clone());
                    actions.push(NextAction {
                        kind: NextActionKind::Optional,
                        target: node.id.clone(),
                        action: "start_plan".into(),
                        command_hint: format!(
                            "git worktree add -b feat/{} <path> {}",
                            node.id.to_lowercase(),
                            snapshot.base_ref
                        ),
                        reason: "all prerequisite dependencies have merged".into(),
                    });
                } else {
                    blocked_by_deps.push(node.id.clone());
                }
            }
            NodeStatus::Cr | NodeStatus::Local => {
                if node.merged_into_base {
                    continue;
                }
                if node.mergeable_to_base == Some(false) {
                    needs_rebase.push(node.id.clone());
                    let hint = node
                        .worktree
                        .as_deref()
                        .map(|wt| format!("git -C {wt} rebase {}", snapshot.base_ref))
                        .unwrap_or_else(|| format!("git rebase {}", snapshot.base_ref));
                    actions.push(NextAction {
                        kind: NextActionKind::Recommended,
                        target: node.id.clone(),
                        action: "rebase".into(),
                        command_hint: hint,
                        reason: format!("conflicts with base ref `{}`", snapshot.base_ref),
                    });
                    continue;
                }
                if !open_deps.is_empty() {
                    blocked_by_deps.push(node.id.clone());
                    actions.push(NextAction {
                        kind: NextActionKind::Waiting,
                        target: node.id.clone(),
                        action: "wait_deps".into(),
                        command_hint: format!("wait for {}", open_deps.join(", ")),
                        reason: format!(
                            "blocked by unmerged dependencies: {}",
                            open_deps.join(", ")
                        ),
                    });
                    continue;
                }
                let peers = active_conflicts
                    .get(node.id.as_str())
                    .cloned()
                    .unwrap_or_default();
                if peers.is_empty() {
                    ready_zero_conflict.push(node.id.clone());
                    let reason = if node.status == NodeStatus::Cr {
                        "all deps merged, clean against base, zero true conflicts with active peers"
                    } else {
                        "all deps merged, clean against base, zero peer conflicts (ready to open CR)"
                    };
                    actions.push(NextAction {
                        kind: NextActionKind::Recommended,
                        target: node.id.clone(),
                        action: if node.status == NodeStatus::Cr {
                            "merge_ready"
                        } else {
                            "open_cr"
                        }
                        .into(),
                        command_hint: node.url.clone().unwrap_or_else(|| {
                            node.branch.clone().unwrap_or_else(|| node.id.clone())
                        }),
                        reason: reason.into(),
                    });
                } else {
                    ready_with_peer_conflict.push(node.id.clone());
                    actions.push(NextAction {
                        kind: NextActionKind::Waiting,
                        target: node.id.clone(),
                        action: "serialize_conflict".into(),
                        command_hint: format!("coordinate merge order with {}", peers.join(", ")),
                        reason: format!(
                            "clean against base but `git merge-tree` conflicts with {}",
                            peers.join(", ")
                        ),
                    });
                }
            }
        }
    }

    // Order recommended actions first, then optional unlocked plans, then waiting items.
    actions.sort_by_key(|a| match a.kind {
        NextActionKind::Recommended if a.action == "rebase" => 0,
        NextActionKind::Recommended => 1,
        NextActionKind::Optional => 2,
        NextActionKind::Waiting => 3,
    });

    NextReport {
        ready_zero_conflict,
        ready_with_peer_conflict,
        needs_rebase,
        blocked_by_deps,
        unlocked_plans,
        conflict_pairs,
        actions,
    }
}

fn pick_serial_first(
    a: &str,
    b: &str,
    nodes_by_id: &BTreeMap<&str, &GraphNode>,
    downstream_count: &BTreeMap<&str, usize>,
) -> (String, String) {
    let node_a = nodes_by_id.get(a);
    let node_b = nodes_by_id.get(b);
    let down_a = downstream_count.get(a).copied().unwrap_or(0);
    let down_b = downstream_count.get(b).copied().unwrap_or(0);
    if down_a != down_b {
        let first = if down_a > down_b { a } else { b };
        return (
            first.to_string(),
            format!(
                "unblocks more downstream nodes ({} vs {})",
                down_a.max(down_b),
                down_a.min(down_b)
            ),
        );
    }
    let cr_a = node_a.is_some_and(|n| n.status == NodeStatus::Cr);
    let cr_b = node_b.is_some_and(|n| n.status == NodeStatus::Cr);
    if cr_a != cr_b {
        let first = if cr_a { a } else { b };
        return (first.to_string(), "already in active review".to_string());
    }
    let churn_a = node_a.map_or(usize::MAX, |n| n.diff.insertions + n.diff.deletions);
    let churn_b = node_b.map_or(usize::MAX, |n| n.diff.insertions + n.diff.deletions);
    if churn_a != churn_b {
        let first = if churn_a < churn_b { a } else { b };
        return (first.to_string(), "smaller diff churn".to_string());
    }
    (a.min(b).to_string(), "stable lexical tie-break".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{DiffStat, FileOverlap, GraphCounts, ProviderStatus};

    fn node(id: &str, status: NodeStatus, deps: &[&str], mergeable: Option<bool>) -> GraphNode {
        GraphNode {
            id: id.into(),
            title: id.into(),
            track: "core".into(),
            stage: Some("l1".into()),
            row: None,
            status,
            phase: None,
            branch: Some(format!("feat/{id}")),
            worktree: Some(format!("/wt/{id}")),
            cr: None,
            url: None,
            sha: Some("abc".into()),
            ps: None,
            ci: None,
            mergeable_to_base: mergeable,
            provider_mergeable: None,
            updated_at: None,
            ahead: 1,
            dirty_files: 0,
            merged_into_base: status == NodeStatus::Merged,
            diff: DiffStat {
                files: 1,
                insertions: 10,
                deletions: 2,
            },
            changed_files: vec![],
            deps: deps.iter().map(|s| (*s).to_string()).collect(),
            summary: String::new(),
            order_note: String::new(),
        }
    }

    #[test]
    fn classifies_ready_rebase_blocked_conflict_and_unlocked_plans() {
        let mut big = node("conflict-b", NodeStatus::Cr, &[], Some(true));
        big.diff.insertions = 200;
        let snap = GraphSnapshot {
            schema: 1,
            generated_at: "2026-12-24T00:00:00Z".into(),
            repo_root: "/repo".into(),
            base_ref: "origin/main".into(),
            base_sha: "000".into(),
            title: "t".into(),
            stages: vec![],
            tracks: vec![],
            nodes: vec![
                node("m", NodeStatus::Merged, &[], Some(true)),
                node("ready", NodeStatus::Cr, &["m"], Some(true)),
                node("dirty-base", NodeStatus::Cr, &[], Some(false)),
                node("blocked", NodeStatus::Cr, &["ready"], Some(true)),
                node("conflict-a", NodeStatus::Cr, &[], Some(true)),
                big,
                node("plan-open", NodeStatus::Plan, &["m"], None),
                node("plan-blocked", NodeStatus::Plan, &["ready"], None),
            ],
            overlaps: vec![FileOverlap {
                a: "conflict-a".into(),
                b: "conflict-b".into(),
                count: 1,
                files: vec!["src/lib.rs".into()],
                conflict: true,
                conflict_files: vec!["src/lib.rs".into()],
                graph: true,
            }],
            counts: GraphCounts::default(),
            provider_status: ProviderStatus::default(),
            layout: None,
            next: None,
        };

        let report = compute_next_actions(&snap);
        assert_eq!(report.ready_zero_conflict, vec!["ready"]);
        assert_eq!(report.needs_rebase, vec!["dirty-base"]);
        assert_eq!(report.blocked_by_deps, vec!["blocked", "plan-blocked"]);
        assert_eq!(report.unlocked_plans, vec!["plan-open"]);
        assert_eq!(
            report.ready_with_peer_conflict,
            vec!["conflict-a", "conflict-b"]
        );
        assert_eq!(report.conflict_pairs.len(), 1);
        assert_eq!(report.conflict_pairs[0].recommended_first, "conflict-a");
    }
}
