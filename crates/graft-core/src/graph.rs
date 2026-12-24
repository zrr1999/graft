//! Snapshot JSON contract consumed by the CLI, agents, and the Svelte dashboard.

use serde::{Deserialize, Serialize};

use crate::layout::GraphLayout;
use crate::next_actions::NextReport;
use crate::plan::{NodeStatus, StageSpec, TrackSpec};

/// Current `graph.json` schema version.
pub const GRAPH_SCHEMA_VERSION: u32 = 1;

/// Line and file churn compared against `base_ref`.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct DiffStat {
    pub files: usize,
    pub insertions: usize,
    pub deletions: usize,
}

/// Pairwise file overlap and `git merge-tree` conflict verdict between two nodes.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct FileOverlap {
    pub a: String,
    pub b: String,
    pub count: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    pub conflict: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflict_files: Vec<String>,
    #[serde(default)]
    pub graph: bool,
}

/// Summary counters rendered in KPI cards and legends.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct GraphCounts {
    pub total: usize,
    pub merged: usize,
    pub cr: usize,
    pub local: usize,
    pub preview: usize,
    pub plan: usize,
    pub conflict_pairs: usize,
    pub ready_zero_conflict: usize,
}

/// Status of the external CR/PR provider query.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProviderStatus {
    pub kind: String,
    pub stale: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// Resolved node state combining declarative plan fields with Git and provider facts.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct GraphNode {
    pub id: String,
    pub title: String,
    pub track: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<usize>,
    pub status: NodeStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cr: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ps: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ci: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mergeable_to_base: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_mergeable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub ahead: usize,
    #[serde(default)]
    pub dirty_files: usize,
    #[serde(default)]
    pub merged_into_base: bool,
    #[serde(default)]
    pub diff: DiffStat,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed_files: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deps: Vec<String>,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub order_note: String,
}

/// Complete graph snapshot persisted as `graph.json` and embedded into `index.html`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GraphSnapshot {
    pub schema: u32,
    pub generated_at: String,
    pub repo_root: String,
    pub base_ref: String,
    pub base_sha: String,
    pub title: String,
    pub stages: Vec<StageSpec>,
    pub tracks: Vec<TrackSpec>,
    pub nodes: Vec<GraphNode>,
    #[serde(default)]
    pub overlaps: Vec<FileOverlap>,
    pub counts: GraphCounts,
    pub provider_status: ProviderStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<GraphLayout>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<NextReport>,
}

/// Maximum number of non-conflict overlap edges marked for SVG drawing so large repos stay legible.
pub const MAX_NON_CONFLICT_GRAPH_OVERLAPS: usize = 24;

/// Recompute `overlap.graph` flags: always draw true conflicts, plus top multi-file overlaps.
pub fn mark_graph_overlaps(overlaps: &mut [FileOverlap]) {
    for ov in overlaps.iter_mut() {
        ov.graph = ov.conflict;
    }
    let mut candidates: Vec<(usize, usize)> = overlaps
        .iter()
        .enumerate()
        .filter(|(_, ov)| !ov.conflict && ov.count >= 3)
        .map(|(idx, ov)| (idx, ov.count))
        .collect();
    candidates.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    for (idx, _) in candidates.into_iter().take(MAX_NON_CONFLICT_GRAPH_OVERLAPS) {
        overlaps[idx].graph = true;
    }
}

/// Recompute summary counters from `nodes`, `overlaps`, and optional `next`.
pub fn compute_counts(
    nodes: &[GraphNode],
    overlaps: &[FileOverlap],
    ready_zero_conflict: usize,
) -> GraphCounts {
    let mut counts = GraphCounts {
        total: nodes.len(),
        conflict_pairs: overlaps.iter().filter(|o| o.conflict).count(),
        ready_zero_conflict,
        ..GraphCounts::default()
    };
    for node in nodes {
        match node.status {
            NodeStatus::Merged => counts.merged += 1,
            NodeStatus::Cr => counts.cr += 1,
            NodeStatus::Local => counts.local += 1,
            NodeStatus::Preview => counts.preview += 1,
            NodeStatus::Plan => counts.plan += 1,
        }
    }
    counts
}
