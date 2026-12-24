//! Pairwise file overlap calculation and parallel `git merge-tree --write-tree` checks.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Mutex;

use graft_core::{FileOverlap, GraphNode};

use crate::GitError;
use crate::cmd::run_git_raw;

/// Result of running `git merge-tree --write-tree` between two commits.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MergeTreeVerdict {
    pub conflict: bool,
    pub conflict_files: Vec<String>,
}

/// Check whether `sha_a` and `sha_b` merge cleanly using `git merge-tree --write-tree`.
pub fn merge_tree_check(
    repo_root: &Path,
    sha_a: &str,
    sha_b: &str,
) -> Result<MergeTreeVerdict, GitError> {
    let out = run_git_raw(
        repo_root,
        &["merge-tree", "--write-tree", "--name-only", sha_a, sha_b],
        None,
    )?;
    match out.status {
        Some(0) => Ok(MergeTreeVerdict {
            conflict: false,
            conflict_files: Vec::new(),
        }),
        Some(1) => {
            let text = String::from_utf8_lossy(&out.stdout);
            // Output format: line 0 is tree OID, followed by conflicted paths up to the first blank line.
            let mut conflict_files = Vec::new();
            for line in text.lines().skip(1) {
                if line.trim().is_empty() {
                    break;
                }
                conflict_files.push(line.to_string());
            }
            Ok(MergeTreeVerdict {
                conflict: true,
                conflict_files,
            })
        }
        other => Err(GitError::CommandFailed {
            args: format!("merge-tree --write-tree --name-only {sha_a} {sha_b}"),
            code: other,
            stderr: out.stderr,
        }),
    }
}

/// Compute all overlapping node pairs and evaluate `git merge-tree` only for pairs sharing files.
pub fn compute_overlaps(
    repo_root: &Path,
    nodes: &[GraphNode],
) -> Result<Vec<FileOverlap>, GitError> {
    let active: Vec<&GraphNode> = nodes
        .iter()
        .filter(|n| {
            n.status.is_active_git_candidate()
                && !n.merged_into_base
                && n.sha.is_some()
                && !n.changed_files.is_empty()
        })
        .collect();

    let file_sets: Vec<BTreeSet<&str>> = active
        .iter()
        .map(|n| n.changed_files.iter().map(String::as_str).collect())
        .collect();

    let mut pairs: Vec<(usize, usize, Vec<String>)> = Vec::new();
    for i in 0..active.len() {
        for j in (i + 1)..active.len() {
            let shared: Vec<String> = file_sets[i]
                .intersection(&file_sets[j])
                .map(|s| (*s).to_string())
                .collect();
            if !shared.is_empty() {
                pairs.push((i, j, shared));
            }
        }
    }

    if pairs.is_empty() {
        return Ok(Vec::new());
    }

    let workers = std::thread::available_parallelism()
        .map(|n| n.get().min(8))
        .unwrap_or(4)
        .min(pairs.len());
    let results: Mutex<Vec<Result<FileOverlap, GitError>>> =
        Mutex::new(Vec::with_capacity(pairs.len()));
    let chunk_size = pairs.len().div_ceil(workers);

    std::thread::scope(|scope| {
        for chunk in pairs.chunks(chunk_size) {
            let active_ref = &active;
            let results_ref = &results;
            scope.spawn(move || {
                let mut local = Vec::with_capacity(chunk.len());
                for (i, j, shared) in chunk {
                    let a = active_ref[*i];
                    let b = active_ref[*j];
                    let sha_a = a.sha.as_deref().unwrap_or_default();
                    let sha_b = b.sha.as_deref().unwrap_or_default();
                    match merge_tree_check(repo_root, sha_a, sha_b) {
                        Ok(verdict) => local.push(Ok(FileOverlap {
                            a: a.id.clone(),
                            b: b.id.clone(),
                            count: shared.len(),
                            files: shared.clone(),
                            conflict: verdict.conflict,
                            conflict_files: verdict.conflict_files,
                            graph: verdict.conflict || shared.len() >= 3,
                        })),
                        Err(err) => local.push(Err(err)),
                    }
                }
                if let Ok(mut guard) = results_ref.lock() {
                    guard.extend(local);
                }
            });
        }
    });

    let collected = results
        .into_inner()
        .map_err(|_| GitError::NoBaseRef("overlap worker mutex poisoned".into()))?;
    let mut overlaps = Vec::with_capacity(collected.len());
    for item in collected {
        overlaps.push(item?);
    }
    overlaps.sort_by(|x, y| {
        y.conflict
            .cmp(&x.conflict)
            .then_with(|| y.count.cmp(&x.count))
            .then_with(|| x.a.cmp(&y.a))
            .then_with(|| x.b.cmp(&y.b))
    });
    graft_core::graph::mark_graph_overlaps(&mut overlaps);
    Ok(overlaps)
}
