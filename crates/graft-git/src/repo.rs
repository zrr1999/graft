//! Repository discovery, worktree enumeration, and per-node Git fact collection.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use graft_core::plan::{
    DEFAULT_SYNC_REF, NodeSpec, NodeStatus, PLAN_SCHEMA_VERSION, PlanConfig, ProviderConfig,
    StageSpec, TrackKind, TrackSpec,
};
use graft_core::{DiffStat, GraphNode};

use crate::GitError;
use crate::cmd::{run_git, run_git_raw};
use crate::overlap::merge_tree_check;

/// Resolved Git repository paths and target base branch.
#[derive(Clone, Debug)]
pub struct RepoContext {
    pub repo_root: PathBuf,
    pub git_common_dir: PathBuf,
    pub base_ref: String,
    pub base_sha: String,
}

/// One entry parsed from `git worktree list --porcelain`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorktreeInfo {
    pub path: PathBuf,
    pub head: Option<String>,
    pub branch: Option<String>,
    pub detached: bool,
    pub bare: bool,
    pub prunable: bool,
}

impl RepoContext {
    /// Discover repository root, shared common git dir, and base ref/SHA.
    pub fn discover(start: &Path, explicit_base: Option<&str>) -> Result<Self, GitError> {
        let repo_root =
            PathBuf::from(run_git(start, &["rev-parse", "--show-toplevel"])?.stdout_trimmed()?);
        let git_common_dir = PathBuf::from(
            run_git(
                &repo_root,
                &["rev-parse", "--path-format=absolute", "--git-common-dir"],
            )?
            .stdout_trimmed()?,
        );
        let base_ref = resolve_base_ref(&repo_root, explicit_base)?;
        let base_sha = run_git(
            &repo_root,
            &["rev-parse", "--verify", &format!("{base_ref}^{{commit}}")],
        )?
        .stdout_trimmed()?;
        Ok(Self {
            repo_root,
            git_common_dir,
            base_ref,
            base_sha,
        })
    }
}

fn resolve_base_ref(repo_root: &Path, explicit: Option<&str>) -> Result<String, GitError> {
    if let Some(base) = explicit {
        let out = run_git_raw(
            repo_root,
            &["rev-parse", "--verify", &format!("{base}^{{commit}}")],
            None,
        )?;
        if out.success() {
            return Ok(base.to_string());
        }
        return Err(GitError::CommandFailed {
            args: format!("rev-parse --verify {base}^{{commit}}"),
            code: out.status,
            stderr: out.stderr,
        });
    }
    for candidate in ["origin/main", "origin/dev", "main", "dev", "HEAD"] {
        let out = run_git_raw(
            repo_root,
            &["rev-parse", "--verify", &format!("{candidate}^{{commit}}")],
            None,
        )?;
        if out.success() {
            return Ok(candidate.to_string());
        }
    }
    Err(GitError::NoBaseRef(repo_root.display().to_string()))
}

/// Enumerate worktrees via `git worktree list --porcelain`.
pub fn list_worktrees(repo_root: &Path) -> Result<Vec<WorktreeInfo>, GitError> {
    let raw = run_git(repo_root, &["worktree", "list", "--porcelain"])?;
    let text = String::from_utf8(raw.stdout)?;
    let mut out = Vec::new();
    let mut cur: Option<WorktreeInfo> = None;

    for line in text.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            if let Some(prev) = cur.take() {
                out.push(prev);
            }
            cur = Some(WorktreeInfo {
                path: PathBuf::from(path),
                head: None,
                branch: None,
                detached: false,
                bare: false,
                prunable: false,
            });
        } else if let Some(info) = cur.as_mut() {
            if let Some(sha) = line.strip_prefix("HEAD ") {
                info.head = Some(sha.to_string());
            } else if let Some(b) = line.strip_prefix("branch ") {
                info.branch = Some(b.strip_prefix("refs/heads/").unwrap_or(b).to_string());
            } else if line == "detached" {
                info.detached = true;
            } else if line == "bare" {
                info.bare = true;
            } else if line.starts_with("prunable") {
                info.prunable = true;
            }
        }
    }
    if let Some(last) = cur.take() {
        out.push(last);
    }
    Ok(out)
}

/// Count dirty tracked/untracked entries in `worktree` without modifying anything.
fn count_dirty_files(worktree: &Path) -> usize {
    match run_git_raw(worktree, &["status", "--porcelain"], None) {
        Ok(out) if out.success() => String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|l| !l.is_empty())
            .count(),
        _ => 0,
    }
}

/// Build an initial [`PlanConfig`] by discovering worktrees and branches ahead of `base_ref`.
pub fn init_plan_from_repo(ctx: &RepoContext) -> Result<PlanConfig, GitError> {
    let worktrees = list_worktrees(&ctx.repo_root)?;
    let repo_name = ctx
        .repo_root
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "repository".into());

    let mut nodes = Vec::new();
    let mut seen_ids = BTreeSet::new();
    let mut seen_branches = BTreeSet::new();

    for wt in &worktrees {
        if wt.bare || wt.prunable {
            continue;
        }
        let Some(ref head_sha) = wt.head else {
            continue;
        };
        if head_sha == &ctx.base_sha && wt.path == ctx.repo_root {
            continue;
        }
        let ahead = commit_ahead_count(&ctx.repo_root, &ctx.base_sha, head_sha);
        let dir_name = wt
            .path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "worktree".into());
        // Skip the primary checkout if it sits cleanly at or behind base.
        if wt.path == ctx.repo_root && ahead == 0 {
            continue;
        }
        let raw_id = unique_id(&dir_name, &mut seen_ids);
        if let Some(ref br) = wt.branch {
            seen_branches.insert(br.clone());
        }
        let status = if ahead == 0 {
            NodeStatus::Merged
        } else {
            NodeStatus::Local
        };
        let worktree = if wt.branch.is_some() {
            None
        } else {
            wt.path
                .strip_prefix(&ctx.repo_root)
                .ok()
                .filter(|rel| !rel.as_os_str().is_empty())
                .map(|rel| rel.to_string_lossy().replace('\\', "/"))
        };
        let title = wt.branch.clone().unwrap_or_else(|| dir_name.clone());
        nodes.push(NodeSpec {
            id: raw_id,
            title,
            track: "main".into(),
            stage: Some("active".into()),
            row: None,
            status,
            branch: wt.branch.clone(),
            worktree,
            cr: None,
            url: None,
            phase: Some(if ahead == 0 {
                "merged".into()
            } else {
                format!("{ahead} ahead")
            }),
            deps: vec![],
            summary: if ahead == 0 {
                format!("No commits ahead of {}.", ctx.base_ref)
            } else {
                format!(
                    "Auto-discovered worktree ({ahead} commit(s) ahead of {}).",
                    ctx.base_ref
                )
            },
            order_note: String::new(),
        });
    }

    // Also include local branches that have no linked worktree and are ahead of base.
    let branches_raw = run_git(
        &ctx.repo_root,
        &[
            "for-each-ref",
            "--format=%(refname:short) %(objectname)",
            "refs/heads",
        ],
    )?;
    for line in String::from_utf8(branches_raw.stdout)?.lines() {
        let Some((branch, sha)) = line.split_once(' ') else {
            continue;
        };
        if seen_branches.contains(branch) {
            continue;
        }
        let ahead = commit_ahead_count(&ctx.repo_root, &ctx.base_sha, sha);
        if ahead == 0 {
            continue;
        }
        let id = unique_id(branch, &mut seen_ids);
        nodes.push(NodeSpec {
            id,
            title: branch.to_string(),
            track: "main".into(),
            stage: Some("active".into()),
            row: None,
            status: NodeStatus::Local,
            branch: Some(branch.to_string()),
            worktree: None,
            cr: None,
            url: None,
            phase: Some(format!("{ahead} ahead")),
            deps: vec![],
            summary: format!(
                "Auto-discovered branch ({ahead} commit(s) ahead of {}).",
                ctx.base_ref
            ),
            order_note: String::new(),
        });
    }

    let sync_remote = detect_default_remote(&ctx.repo_root);
    Ok(PlanConfig {
        schema: PLAN_SCHEMA_VERSION,
        title: format!("{repo_name} CR Merge Graph"),
        base_ref: Some(ctx.base_ref.clone()),
        sync_remote,
        sync_ref: DEFAULT_SYNC_REF.to_string(),
        provider: ProviderConfig::default(),
        stages: vec![
            StageSpec {
                id: "active".into(),
                title: "Active Work".into(),
                sub: "Discovered branches & worktrees".into(),
                preview: false,
            },
            StageSpec {
                id: "review".into(),
                title: "In Review".into(),
                sub: "Open CRs / PRs".into(),
                preview: false,
            },
            StageSpec {
                id: "landed".into(),
                title: "Landed / Preview".into(),
                sub: "Merged or integration previews".into(),
                preview: true,
            },
        ],
        tracks: vec![
            TrackSpec {
                id: "main".into(),
                label: "Mainline".into(),
                short: Some("Main".into()),
                kind: TrackKind::Lane,
                sub: "Primary development branches and worktrees".into(),
            },
            TrackSpec {
                id: "fast".into(),
                label: "Zero-Conflict Strip".into(),
                short: Some("Fast".into()),
                kind: TrackKind::Strip,
                sub: "Independent changes with no dependencies".into(),
            },
        ],
        nodes,
    })
}

fn detect_default_remote(repo_root: &Path) -> Option<String> {
    let out = run_git_raw(repo_root, &["remote"], None).ok()?;
    if !out.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let remotes: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    if remotes.contains(&"origin") {
        Some("origin".into())
    } else {
        remotes.first().map(|s| (*s).to_string())
    }
}

fn unique_id(raw: &str, seen: &mut BTreeSet<String>) -> String {
    let base: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    let stem = if base.is_empty() {
        "node".to_string()
    } else {
        base
    };
    if seen.insert(stem.clone()) {
        return stem;
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{stem}-{n}");
        if seen.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}

fn commit_ahead_count(repo_root: &Path, base_sha: &str, target_sha: &str) -> usize {
    let range = format!("{base_sha}..{target_sha}");
    match run_git_raw(repo_root, &["rev-list", "--count", &range], None) {
        Ok(out) if out.success() => String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse::<usize>()
            .unwrap_or(0),
        _ => 0,
    }
}

fn is_ancestor(repo_root: &Path, candidate_sha: &str, base_sha: &str) -> bool {
    run_git_raw(
        repo_root,
        &["merge-base", "--is-ancestor", candidate_sha, base_sha],
        None,
    )
    .is_ok_and(|o| o.success())
}

/// Collect live Git diffstats, dirty counts, ancestry, and base mergeability for all plan nodes.
pub fn collect_node_facts(
    ctx: &RepoContext,
    plan: &PlanConfig,
) -> Result<Vec<GraphNode>, GitError> {
    let worktrees = list_worktrees(&ctx.repo_root)?;
    let wt_by_branch: BTreeMap<&str, &WorktreeInfo> = worktrees
        .iter()
        .filter_map(|wt| wt.branch.as_deref().map(|b| (b, wt)))
        .collect();
    let wt_by_path: BTreeMap<String, &WorktreeInfo> = worktrees
        .iter()
        .map(|wt| (wt.path.display().to_string(), wt))
        .collect();

    let mut out = Vec::with_capacity(plan.nodes.len());
    for spec in &plan.nodes {
        let matched_wt = spec
            .worktree
            .as_deref()
            .and_then(|p| {
                wt_by_path.get(p).copied().or_else(|| {
                    let path = Path::new(p);
                    if path.is_relative() {
                        let joined = ctx.repo_root.join(path).display().to_string();
                        wt_by_path.get(&joined).copied()
                    } else {
                        None
                    }
                })
            })
            .or_else(|| {
                spec.branch
                    .as_deref()
                    .and_then(|b| wt_by_branch.get(b).copied())
            });

        let resolved_ref = resolve_node_commit(ctx, spec, matched_wt);
        let (sha, ahead, merged_into_base, diff, changed_files, mergeable_to_base) =
            if let Some(commit_sha) = resolved_ref {
                let merged = is_ancestor(&ctx.repo_root, &commit_sha, &ctx.base_sha);
                let ahead = if merged {
                    0
                } else {
                    commit_ahead_count(&ctx.repo_root, &ctx.base_sha, &commit_sha)
                };
                let (diff, files) = if merged {
                    (DiffStat::default(), Vec::new())
                } else {
                    diff_numstat(&ctx.repo_root, &ctx.base_sha, &commit_sha)?
                };
                let mergeable = if merged || ahead == 0 {
                    Some(true)
                } else {
                    match merge_tree_check(&ctx.repo_root, &ctx.base_sha, &commit_sha) {
                        Ok(res) => Some(!res.conflict),
                        Err(_) => None,
                    }
                };
                (Some(commit_sha), ahead, merged, diff, files, mergeable)
            } else {
                (None, 0, false, DiffStat::default(), Vec::new(), None)
            };

        let dirty_files = matched_wt
            .filter(|wt| wt.path.is_dir())
            .map_or(0, |wt| count_dirty_files(&wt.path));
        let status = if merged_into_base && spec.status.is_active_git_candidate() {
            NodeStatus::Merged
        } else {
            spec.status
        };

        out.push(GraphNode {
            id: spec.id.clone(),
            title: spec.title.clone(),
            track: spec.track.clone(),
            stage: spec.stage.clone(),
            row: spec.row,
            status,
            phase: spec.phase.clone(),
            branch: spec
                .branch
                .clone()
                .or_else(|| matched_wt.and_then(|w| w.branch.clone())),
            worktree: spec
                .worktree
                .clone()
                .or_else(|| matched_wt.map(|w| w.path.display().to_string())),
            cr: spec.cr.clone(),
            url: spec.url.clone(),
            sha,
            ps: None,
            ci: None,
            mergeable_to_base,
            provider_mergeable: None,
            updated_at: None,
            ahead,
            dirty_files,
            merged_into_base,
            diff,
            changed_files,
            deps: spec.deps.clone(),
            summary: spec.summary.clone(),
            order_note: spec.order_note.clone(),
        });
    }
    Ok(out)
}

fn resolve_node_commit(
    ctx: &RepoContext,
    spec: &NodeSpec,
    matched_wt: Option<&WorktreeInfo>,
) -> Option<String> {
    if let Some(ref branch) = spec.branch {
        let out = run_git_raw(
            &ctx.repo_root,
            &["rev-parse", "--verify", &format!("{branch}^{{commit}}")],
            None,
        )
        .ok()?;
        if out.success() {
            return out.stdout_trimmed().ok();
        }
    }
    if let Some(wt) = matched_wt
        && let Some(ref sha) = wt.head
    {
        return Some(sha.clone());
    }
    None
}

/// Parse `git diff --numstat -z <base>...<target>` including rename entries and binary files.
fn diff_numstat(
    repo_root: &Path,
    base_sha: &str,
    target_sha: &str,
) -> Result<(DiffStat, Vec<String>), GitError> {
    let range = format!("{base_sha}...{target_sha}");
    let out = run_git(repo_root, &["diff", "--numstat", "-z", &range])?;
    let mut insertions = 0usize;
    let mut deletions = 0usize;
    let mut files = BTreeSet::new();

    let mut iter = out.stdout.split(|b| *b == 0);
    while let Some(chunk) = iter.next() {
        if chunk.is_empty() {
            continue;
        }
        let line = String::from_utf8_lossy(chunk);
        let mut parts = line.splitn(3, '\t');
        let (Some(ins_s), Some(del_s), Some(rest)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if let Ok(ins) = ins_s.parse::<usize>() {
            insertions += ins;
        }
        if let Ok(del) = del_s.parse::<usize>() {
            deletions += del;
        }
        if rest.is_empty() {
            // Rename record in -z mode: old\0new\0 follow immediately.
            let old = iter.next().unwrap_or_default();
            let new = iter.next().unwrap_or_default();
            if !old.is_empty() {
                files.insert(String::from_utf8_lossy(old).into_owned());
            }
            if !new.is_empty() {
                files.insert(String::from_utf8_lossy(new).into_owned());
            }
        } else {
            files.insert(rest.to_string());
        }
    }

    let changed_files: Vec<String> = files.into_iter().collect();
    let diff = DiffStat {
        files: changed_files.len(),
        insertions,
        deletions,
    };
    Ok((diff, changed_files))
}
