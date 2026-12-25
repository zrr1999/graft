//! Generic external command provider speaking JSON over stdin/stdout.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use graft_core::{GraphNode, ProviderStatus};
use serde::{Deserialize, Serialize};

use crate::{ProviderOverlay, ProviderReport};

#[derive(Serialize)]
struct CustomRequest<'a> {
    repo_root: String,
    base_ref: &'a str,
    nodes: Vec<CustomNodeInput<'a>>,
}

#[derive(Serialize)]
struct CustomNodeInput<'a> {
    id: &'a str,
    branch: Option<&'a str>,
    cr: Option<&'a str>,
    status: &'static str,
}

#[derive(Deserialize)]
struct CustomResponse {
    #[serde(default)]
    patches: BTreeMap<String, ProviderOverlay>,
    #[serde(default)]
    warnings: Vec<String>,
}

pub(crate) fn fetch_custom(
    command: &[String],
    repo_root: &Path,
    base_ref: &str,
    nodes: &[GraphNode],
) -> ProviderReport {
    let Some((prog, args)) = command.split_first() else {
        return stale_report("custom provider command is empty".into());
    };
    let req = CustomRequest {
        repo_root: repo_root.display().to_string(),
        base_ref,
        nodes: nodes
            .iter()
            .map(|n| CustomNodeInput {
                id: n.id.as_str(),
                branch: n.branch.as_deref(),
                cr: n.cr.as_deref(),
                status: n.status.label(),
            })
            .collect(),
    };
    let payload = match serde_json::to_vec(&req) {
        Ok(b) => b,
        Err(err) => {
            return stale_report(format!("failed to encode custom provider request: {err}"));
        }
    };

    let mut child = match Command::new(prog)
        .args(args)
        .current_dir(repo_root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(err) => {
            return stale_report(format!("failed to launch custom provider `{prog}`: {err}"));
        }
    };
    if let Some(mut stdin) = child.stdin.take()
        && let Err(err) = stdin.write_all(&payload)
    {
        let _ = child.wait();
        return stale_report(format!("failed to write custom provider stdin: {err}"));
    }
    let output = match child.wait_with_output() {
        Ok(o) => o,
        Err(err) => return stale_report(format!("failed waiting on custom provider: {err}")),
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return stale_report(format!(
            "custom provider exited {:?}: {stderr}",
            output.status.code()
        ));
    }
    match serde_json::from_slice::<CustomResponse>(&output.stdout) {
        Ok(resp) => ProviderReport {
            patches: resp.patches,
            status: ProviderStatus {
                kind: "custom".into(),
                stale: false,
                warnings: resp.warnings,
            },
        },
        Err(err) => stale_report(format!("invalid JSON from custom provider: {err}")),
    }
}

fn stale_report(warning: String) -> ProviderReport {
    ProviderReport {
        patches: BTreeMap::new(),
        status: ProviderStatus {
            kind: "custom".into(),
            stale: true,
            warnings: vec![warning],
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use graft_core::{DiffStat, NodeStatus};

    fn dummy_node() -> GraphNode {
        GraphNode {
            id: "cr-101".into(),
            title: "T".into(),
            track: "main".into(),
            stage: Some("l1".into()),
            row: None,
            status: NodeStatus::Local,
            phase: None,
            branch: Some("feat/x".into()),
            worktree: None,
            cr: Some("101".into()),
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
        }
    }

    #[test]
    fn parses_custom_provider_json_response() {
        let script = r#"import json, sys; req = json.load(sys.stdin); assert req["nodes"][0]["id"] == "cr-101"; print(json.dumps({"patches": {"cr-101": {"status": "cr", "ps": "PS3", "ci": "success", "mergeable": True, "url": "https://example.test/101"}}, "warnings": []}))"#;
        let report = fetch_custom(
            &["python3".into(), "-c".into(), script.into()],
            Path::new("."),
            "origin/main",
            &[dummy_node()],
        );
        assert!(!report.status.stale);
        let ov = report.patches.get("cr-101").unwrap();
        assert_eq!(ov.status, Some(NodeStatus::Cr));
        assert_eq!(ov.ps.as_deref(), Some("PS3"));
        assert_eq!(ov.ci.as_deref(), Some("success"));
        assert_eq!(ov.mergeable, Some(true));
    }

    #[test]
    fn degrades_gracefully_on_provider_failure() {
        let report = fetch_custom(
            &[
                "python3".into(),
                "-c".into(),
                "import sys; sys.stderr.write('auth expired'); sys.exit(2)".into(),
            ],
            Path::new("."),
            "origin/main",
            &[dummy_node()],
        );
        assert!(report.status.stale);
        assert!(report.patches.is_empty());
        assert!(report.status.warnings[0].contains("auth expired"));
    }
}
