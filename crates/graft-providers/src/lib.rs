//! Read-only external CR/PR status providers (`none`, `github`, and `custom` JSON protocol).

mod custom;
mod github;

use std::collections::BTreeMap;
use std::path::Path;

use graft_core::{GraphNode, NodeStatus, ProviderConfig, ProviderKind, ProviderStatus};
use serde::{Deserialize, Serialize};

/// Per-node metadata overlay returned by a provider.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProviderOverlay {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<NodeStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ps: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ci: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mergeable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

/// Aggregated result from querying an external provider.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProviderReport {
    pub patches: BTreeMap<String, ProviderOverlay>,
    pub status: ProviderStatus,
}

/// Query the configured provider; failures degrade gracefully with `stale = true`.
pub fn fetch_provider_status(
    config: &ProviderConfig,
    repo_root: &Path,
    base_ref: &str,
    nodes: &[GraphNode],
    disabled: bool,
) -> ProviderReport {
    let kind_name = match config.kind {
        ProviderKind::None => "none",
        ProviderKind::Github => "github",
        ProviderKind::Custom => "custom",
    };
    if disabled || matches!(config.kind, ProviderKind::None) {
        return ProviderReport {
            patches: BTreeMap::new(),
            status: ProviderStatus {
                kind: if disabled {
                    format!("{kind_name} (skipped)")
                } else {
                    kind_name.to_string()
                },
                stale: false,
                warnings: Vec::new(),
            },
        };
    }

    match config.kind {
        ProviderKind::Github => github::fetch_github(repo_root, nodes),
        ProviderKind::Custom => custom::fetch_custom(&config.command, repo_root, base_ref, nodes),
        ProviderKind::None => unreachable!(),
    }
}

/// Apply provider overlays onto `nodes` without clobbering local Git diff/conflict facts.
pub fn apply_overlays(nodes: &mut [GraphNode], overlays: &BTreeMap<String, ProviderOverlay>) {
    for node in nodes {
        let Some(ov) = overlays.get(&node.id) else {
            continue;
        };
        if let Some(status) = ov.status {
            node.status = status;
        }
        if ov.ps.is_some() {
            node.ps.clone_from(&ov.ps);
        }
        if ov.ci.is_some() {
            node.ci.clone_from(&ov.ci);
        }
        if ov.mergeable.is_some() {
            node.provider_mergeable = ov.mergeable;
        }
        if ov.url.is_some() {
            node.url.clone_from(&ov.url);
        }
        if ov.updated_at.is_some() {
            node.updated_at.clone_from(&ov.updated_at);
        }
    }
}
