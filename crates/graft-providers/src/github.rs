//! Read-only GitHub PR provider backed by the local authenticated `gh` CLI.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use graft_core::{GraphNode, NodeStatus, ProviderStatus};
use serde::Deserialize;

use crate::{ProviderOverlay, ProviderReport};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GhPr {
    number: u64,
    state: String,
    #[serde(default)]
    is_draft: bool,
    head_ref_name: String,
    url: String,
    #[serde(default)]
    mergeable: Option<String>,
    #[serde(default)]
    status_check_rollup: Option<Vec<GhCheck>>,
    #[serde(default)]
    updated_at: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GhCheck {
    #[serde(default)]
    conclusion: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    state: Option<String>,
}

pub(crate) fn fetch_github(repo_root: &Path, nodes: &[GraphNode]) -> ProviderReport {
    let output = match Command::new("gh")
        .args([
            "pr",
            "list",
            "--state",
            "all",
            "--limit",
            "200",
            "--json",
            "number,title,state,isDraft,headRefName,baseRefName,url,mergeable,statusCheckRollup,updatedAt",
        ])
        .current_dir(repo_root)
        .env("GH_PROMPT_DISABLED", "1")
        .output()
    {
        Ok(o) => o,
        Err(err) => return stale_github(format!("gh CLI unavailable: {err}")),
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return stale_github(format!("gh pr list failed (non-interactive): {stderr}"));
    }
    let prs: Vec<GhPr> = match serde_json::from_slice(&output.stdout) {
        Ok(v) => v,
        Err(err) => return stale_github(format!("failed to parse gh pr list JSON: {err}")),
    };
    ProviderReport {
        patches: map_prs_to_overlays(&prs, nodes),
        status: ProviderStatus {
            kind: "github".into(),
            stale: false,
            warnings: Vec::new(),
        },
    }
}

fn map_prs_to_overlays(prs: &[GhPr], nodes: &[GraphNode]) -> BTreeMap<String, ProviderOverlay> {
    let by_num: BTreeMap<String, &GhPr> = prs.iter().map(|p| (p.number.to_string(), p)).collect();
    let by_branch: BTreeMap<&str, &GhPr> =
        prs.iter().map(|p| (p.head_ref_name.as_str(), p)).collect();

    let mut out = BTreeMap::new();
    for node in nodes {
        let pr = node
            .cr
            .as_deref()
            .and_then(|c| by_num.get(c).copied())
            .or_else(|| {
                node.branch
                    .as_deref()
                    .and_then(|b| by_branch.get(b).copied())
            });
        let Some(pr) = pr else {
            continue;
        };
        let status = match pr.state.as_str() {
            "MERGED" => Some(NodeStatus::Merged),
            "OPEN" => Some(NodeStatus::Cr),
            _ => None,
        };
        let mergeable = match pr.mergeable.as_deref() {
            Some("MERGEABLE") => Some(true),
            Some("CONFLICTING") => Some(false),
            _ => None,
        };
        let ci = pr.status_check_rollup.as_deref().and_then(summarize_checks);
        let ps = if pr.is_draft {
            Some("Draft".into())
        } else {
            Some(format!("PR #{}", pr.number))
        };
        out.insert(
            node.id.clone(),
            ProviderOverlay {
                status,
                ps,
                ci,
                mergeable,
                url: Some(pr.url.clone()),
                updated_at: pr.updated_at.clone(),
            },
        );
    }
    out
}

fn summarize_checks(checks: &[GhCheck]) -> Option<String> {
    if checks.is_empty() {
        return None;
    }
    let mut failed = false;
    let mut pending = false;
    for chk in checks {
        let val = chk
            .conclusion
            .as_deref()
            .or(chk.state.as_deref())
            .or(chk.status.as_deref())
            .unwrap_or("")
            .to_uppercase();
        if matches!(
            val.as_str(),
            "FAILURE" | "ERROR" | "TIMED_OUT" | "CANCELLED" | "ACTION_REQUIRED"
        ) {
            failed = true;
        } else if matches!(
            val.as_str(),
            "PENDING" | "IN_PROGRESS" | "QUEUED" | "EXPECTED"
        ) {
            pending = true;
        }
    }
    if failed {
        Some("failure".into())
    } else if pending {
        Some("pending".into())
    } else {
        Some("success".into())
    }
}

fn stale_github(warning: String) -> ProviderReport {
    ProviderReport {
        patches: BTreeMap::new(),
        status: ProviderStatus {
            kind: "github".into(),
            stale: true,
            warnings: vec![warning],
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use graft_core::DiffStat;

    #[test]
    fn maps_gh_prs_by_cr_or_branch() {
        let prs: Vec<GhPr> = serde_json::from_str(
            r#"[
              {"number": 42, "state": "OPEN", "isDraft": true, "headRefName": "feat/a", "url": "https://github.com/o/r/pull/42", "mergeable": "MERGEABLE", "statusCheckRollup": [{"conclusion": "SUCCESS"}], "updatedAt": "2026-12-24T10:00:00Z"},
              {"number": 43, "state": "MERGED", "isDraft": false, "headRefName": "feat/b", "url": "https://github.com/o/r/pull/43", "mergeable": "UNKNOWN", "statusCheckRollup": [{"conclusion": "FAILURE"}], "updatedAt": "2026-12-24T11:00:00Z"}
            ]"#,
        )
        .unwrap();
        let make = |id: &str, branch: &str, cr: Option<&str>| GraphNode {
            id: id.into(),
            title: id.into(),
            track: "main".into(),
            stage: Some("l1".into()),
            row: None,
            status: NodeStatus::Local,
            phase: None,
            branch: Some(branch.into()),
            worktree: None,
            cr: cr.map(String::from),
            url: None,
            sha: None,
            ps: None,
            ci: None,
            mergeable_to_base: None,
            provider_mergeable: None,
            updated_at: None,
            ahead: 1,
            dirty_files: 0,
            merged_into_base: false,
            diff: DiffStat::default(),
            changed_files: vec![],
            deps: vec![],
            summary: String::new(),
            order_note: String::new(),
        };
        let nodes = vec![make("n1", "feat/a", None), make("n2", "other", Some("43"))];
        let map = map_prs_to_overlays(&prs, &nodes);
        assert_eq!(map["n1"].status, Some(NodeStatus::Cr));
        assert_eq!(map["n1"].ps.as_deref(), Some("Draft"));
        assert_eq!(map["n1"].ci.as_deref(), Some("success"));
        assert_eq!(map["n1"].mergeable, Some(true));
        assert_eq!(map["n2"].status, Some(NodeStatus::Merged));
        assert_eq!(map["n2"].ci.as_deref(), Some("failure"));
        assert_eq!(map["n2"].mergeable, None);
    }
}
