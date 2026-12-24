//! Declarative `plan.toml` schema and strict DAG validation.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// Current `plan.toml` schema version.
pub const PLAN_SCHEMA_VERSION: u32 = 1;

/// Default hidden Git reference used to synchronize `plan.toml`.
pub const DEFAULT_SYNC_REF: &str = "refs/graft/plan";

fn default_schema() -> u32 {
    PLAN_SCHEMA_VERSION
}

fn default_sync_ref() -> String {
    DEFAULT_SYNC_REF.to_string()
}

/// Errors returned while parsing or validating a [`PlanConfig`].
#[derive(Debug, thiserror::Error)]
pub enum PlanError {
    #[error("failed to parse plan TOML: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("failed to serialize plan TOML: {0}")]
    TomlSerialize(#[from] toml::ser::Error),
    #[error("unsupported plan schema version {found} (expected {PLAN_SCHEMA_VERSION})")]
    UnsupportedSchema { found: u32 },
    #[error("plan must define at least one stage")]
    NoStages,
    #[error("plan must define at least one track")]
    NoTracks,
    #[error("duplicate {kind} id `{id}`")]
    DuplicateId { kind: &'static str, id: String },
    #[error("node `{node}` references unknown track `{track}`")]
    UnknownTrack { node: String, track: String },
    #[error("node `{node}` in track `{track}` requires a valid stage")]
    MissingStage { node: String, track: String },
    #[error("node `{node}` references unknown stage `{stage}`")]
    UnknownStage { node: String, stage: String },
    #[error("node `{node}` depends on unknown node `{dep}`")]
    UnknownDep { node: String, dep: String },
    #[error("node `{node}` cannot depend on itself")]
    SelfDep { node: String },
    #[error("dependency cycle detected: {cycle}")]
    Cycle { cycle: String },
    #[error("custom provider requires a non-empty `command` array")]
    MissingProviderCommand,
    #[error(
        "sync_ref `{0}` must start with `refs/` and must not start with `refs/heads/` or `refs/tags/`"
    )]
    InvalidSyncRef(String),
}

/// Root configuration loaded from `plan.toml` or `graft.toml`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PlanConfig {
    #[serde(default = "default_schema")]
    pub schema: u32,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub base_ref: Option<String>,
    #[serde(default)]
    pub sync_remote: Option<String>,
    #[serde(default = "default_sync_ref")]
    pub sync_ref: String,
    #[serde(default)]
    pub provider: ProviderConfig,
    #[serde(default)]
    pub stages: Vec<StageSpec>,
    #[serde(default)]
    pub tracks: Vec<TrackSpec>,
    #[serde(default)]
    pub nodes: Vec<NodeSpec>,
}

/// External code review status provider configuration.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProviderConfig {
    #[serde(default)]
    pub kind: ProviderKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub command: Vec<String>,
}

/// Supported provider kinds.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    #[default]
    None,
    Github,
    Custom,
}

/// Column header representing a progression stage.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct StageSpec {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub sub: String,
    #[serde(default)]
    pub preview: bool,
}

/// Horizontal group of nodes.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TrackSpec {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub short: Option<String>,
    #[serde(default)]
    pub kind: TrackKind,
    #[serde(default)]
    pub sub: String,
}

/// Track rendering style.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    #[default]
    Lane,
    Band,
    Strip,
}

/// Lifecycle status for a CR or planning node.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeStatus {
    Merged,
    Cr,
    #[default]
    Local,
    Preview,
    Plan,
}

impl NodeStatus {
    /// Whether this node represents work already landed on the base branch.
    pub fn is_merged(self) -> bool {
        matches!(self, Self::Merged)
    }

    /// Whether this node participates in live Git overlap/conflict evaluation.
    pub fn is_active_git_candidate(self) -> bool {
        matches!(self, Self::Cr | Self::Local)
    }

    /// Short display label used in reports and the web UI.
    pub fn label(self) -> &'static str {
        match self {
            Self::Merged => "merged",
            Self::Cr => "cr",
            Self::Local => "local",
            Self::Preview => "preview",
            Self::Plan => "plan",
        }
    }
}

/// Declarative specification of one node in the CR graph.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct NodeSpec {
    pub id: String,
    pub title: String,
    pub track: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<usize>,
    #[serde(default)]
    pub status: NodeStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cr: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deps: Vec<String>,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub order_note: String,
}

impl PlanConfig {
    /// Parse TOML text and validate all invariants.
    pub fn from_toml_str(input: &str) -> Result<Self, PlanError> {
        let plan: Self = toml::from_str(input)?;
        plan.validate()?;
        Ok(plan)
    }

    /// Serialize to pretty TOML text after validating invariants.
    pub fn to_toml_string(&self) -> Result<String, PlanError> {
        self.validate()?;
        Ok(toml::to_string_pretty(self)?)
    }

    /// Validate schema version, identifier uniqueness, references, provider config, and acyclicity.
    pub fn validate(&self) -> Result<(), PlanError> {
        if self.schema != PLAN_SCHEMA_VERSION {
            return Err(PlanError::UnsupportedSchema { found: self.schema });
        }
        if !self.sync_ref.starts_with("refs/")
            || self.sync_ref.starts_with("refs/heads/")
            || self.sync_ref.starts_with("refs/tags/")
        {
            return Err(PlanError::InvalidSyncRef(self.sync_ref.clone()));
        }
        if matches!(self.provider.kind, ProviderKind::Custom)
            && (self.provider.command.is_empty()
                || self.provider.command.iter().all(|s| s.trim().is_empty()))
        {
            return Err(PlanError::MissingProviderCommand);
        }
        if self.stages.is_empty() {
            return Err(PlanError::NoStages);
        }
        if self.tracks.is_empty() {
            return Err(PlanError::NoTracks);
        }

        let mut stage_ids = BTreeSet::new();
        for stage in &self.stages {
            if stage.id.is_empty() || !stage_ids.insert(stage.id.as_str()) {
                return Err(PlanError::DuplicateId {
                    kind: "stage",
                    id: stage.id.clone(),
                });
            }
        }

        let mut track_kinds = BTreeMap::new();
        for track in &self.tracks {
            if track.id.is_empty() || track_kinds.insert(track.id.as_str(), track.kind).is_some() {
                return Err(PlanError::DuplicateId {
                    kind: "track",
                    id: track.id.clone(),
                });
            }
        }

        let mut node_map = BTreeMap::new();
        for node in &self.nodes {
            if node.id.is_empty() || node_map.insert(node.id.as_str(), node).is_some() {
                return Err(PlanError::DuplicateId {
                    kind: "node",
                    id: node.id.clone(),
                });
            }
            let Some(&kind) = track_kinds.get(node.track.as_str()) else {
                return Err(PlanError::UnknownTrack {
                    node: node.id.clone(),
                    track: node.track.clone(),
                });
            };
            match (&node.stage, kind) {
                (Some(stage), _) if !stage.is_empty() => {
                    if !stage_ids.contains(stage.as_str()) {
                        return Err(PlanError::UnknownStage {
                            node: node.id.clone(),
                            stage: stage.clone(),
                        });
                    }
                }
                (_, TrackKind::Lane) => {
                    return Err(PlanError::MissingStage {
                        node: node.id.clone(),
                        track: node.track.clone(),
                    });
                }
                (_, TrackKind::Band | TrackKind::Strip) => {}
            }
        }

        for node in &self.nodes {
            for dep in &node.deps {
                if dep == &node.id {
                    return Err(PlanError::SelfDep {
                        node: node.id.clone(),
                    });
                }
                if !node_map.contains_key(dep.as_str()) {
                    return Err(PlanError::UnknownDep {
                        node: node.id.clone(),
                        dep: dep.clone(),
                    });
                }
            }
        }

        detect_cycle(&self.nodes)?;
        Ok(())
    }
}

fn detect_cycle(nodes: &[NodeSpec]) -> Result<(), PlanError> {
    #[derive(Clone, Copy, Eq, PartialEq)]
    enum Mark {
        Visiting,
        Visited,
    }

    let deps_by_id: BTreeMap<&str, &[String]> = nodes
        .iter()
        .map(|n| (n.id.as_str(), n.deps.as_slice()))
        .collect();
    let mut marks: BTreeMap<&str, Mark> = BTreeMap::new();
    let mut stack: Vec<&str> = Vec::new();

    fn dfs<'a>(
        id: &'a str,
        deps_by_id: &BTreeMap<&'a str, &'a [String]>,
        marks: &mut BTreeMap<&'a str, Mark>,
        stack: &mut Vec<&'a str>,
    ) -> Result<(), PlanError> {
        if let Some(mark) = marks.get(id) {
            if *mark == Mark::Visiting {
                let start = stack.iter().position(|item| *item == id).unwrap_or(0);
                let mut cycle: Vec<&str> = stack[start..].to_vec();
                cycle.push(id);
                return Err(PlanError::Cycle {
                    cycle: cycle.join(" -> "),
                });
            }
            return Ok(());
        }
        marks.insert(id, Mark::Visiting);
        stack.push(id);
        if let Some(deps) = deps_by_id.get(id) {
            for dep in *deps {
                dfs(dep.as_str(), deps_by_id, marks, stack)?;
            }
        }
        stack.pop();
        marks.insert(id, Mark::Visited);
        Ok(())
    }

    for node in nodes {
        dfs(node.id.as_str(), &deps_by_id, &mut marks, &mut stack)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_plan() -> PlanConfig {
        PlanConfig {
            schema: PLAN_SCHEMA_VERSION,
            title: "Sample".into(),
            base_ref: Some("origin/main".into()),
            sync_remote: Some("origin".into()),
            sync_ref: DEFAULT_SYNC_REF.into(),
            provider: ProviderConfig::default(),
            stages: vec![StageSpec {
                id: "l1".into(),
                title: "L1".into(),
                sub: String::new(),
                preview: false,
            }],
            tracks: vec![
                TrackSpec {
                    id: "main".into(),
                    label: "Main".into(),
                    short: None,
                    kind: TrackKind::Lane,
                    sub: String::new(),
                },
                TrackSpec {
                    id: "fast".into(),
                    label: "Fast".into(),
                    short: None,
                    kind: TrackKind::Strip,
                    sub: String::new(),
                },
            ],
            nodes: vec![
                NodeSpec {
                    id: "a".into(),
                    title: "A".into(),
                    track: "main".into(),
                    stage: Some("l1".into()),
                    row: None,
                    status: NodeStatus::Cr,
                    branch: Some("feat/a".into()),
                    worktree: None,
                    cr: None,
                    url: None,
                    phase: None,
                    deps: vec![],
                    summary: String::new(),
                    order_note: String::new(),
                },
                NodeSpec {
                    id: "b".into(),
                    title: "B".into(),
                    track: "fast".into(),
                    stage: None,
                    row: None,
                    status: NodeStatus::Local,
                    branch: Some("feat/b".into()),
                    worktree: None,
                    cr: None,
                    url: None,
                    phase: None,
                    deps: vec!["a".into()],
                    summary: String::new(),
                    order_note: String::new(),
                },
            ],
        }
    }

    #[test]
    fn round_trips_valid_toml() {
        let plan = sample_plan();
        let text = plan.to_toml_string().unwrap();
        let parsed = PlanConfig::from_toml_str(&text).unwrap();
        assert_eq!(parsed, plan);
    }

    #[test]
    fn rejects_cycle_with_path() {
        let mut plan = sample_plan();
        plan.nodes[0].deps = vec!["b".into()];
        let err = plan.validate().unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("cycle"), "unexpected error: {msg}");
        assert!(msg.contains("a -> b -> a"), "unexpected cycle: {msg}");
    }

    #[test]
    fn rejects_visible_branch_sync_ref() {
        let mut plan = sample_plan();
        plan.sync_ref = "refs/heads/graft-plan".into();
        assert!(matches!(plan.validate(), Err(PlanError::InvalidSyncRef(_))));
    }

    #[test]
    fn rejects_custom_provider_without_command() {
        let mut plan = sample_plan();
        plan.provider = ProviderConfig {
            kind: ProviderKind::Custom,
            command: vec![],
        };
        assert!(matches!(
            plan.validate(),
            Err(PlanError::MissingProviderCommand)
        ));
    }

    #[test]
    fn rejects_lane_node_missing_stage() {
        let mut plan = sample_plan();
        plan.nodes[0].stage = None;
        assert!(matches!(
            plan.validate(),
            Err(PlanError::MissingStage { .. })
        ));
    }
}
