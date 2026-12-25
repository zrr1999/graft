//! Core data models, plan validation, decision inference, and swimlane DAG routing.

pub mod graph;
pub mod layout;
pub mod next_actions;
pub mod plan;

pub use graph::{
    DiffStat, FileOverlap, GRAPH_SCHEMA_VERSION, GraphCounts, GraphNode, GraphSnapshot,
    ProviderStatus, compute_counts, mark_graph_overlaps,
};
pub use layout::{ColumnHeader, GraphLayout, LaneBand, NodePos, RoutedEdge, compute_layout};
pub use next_actions::{
    ConflictPair, NextAction, NextActionKind, NextReport, compute_next_actions,
};
pub use plan::{
    DEFAULT_SYNC_REF, NodeSpec, NodeStatus, PLAN_SCHEMA_VERSION, PlanConfig, PlanError,
    ProviderConfig, ProviderKind, StageSpec, TrackKind, TrackSpec,
};
