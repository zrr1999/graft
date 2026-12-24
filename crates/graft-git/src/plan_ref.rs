//! Plan file resolution and hidden `refs/graft/plan` Git transport (zero checkout).

use std::fs;
use std::path::{Path, PathBuf};

use crate::GitError;
use crate::cmd::{run_git, run_git_raw, run_git_stdin};
use crate::repo::RepoContext;

/// Origin of the resolved `plan.toml` file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlanSource {
    Explicit,
    RepoTracked,
    CommonDir,
}

/// Resolved path and source classification for `plan.toml`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlanLocation {
    pub path: PathBuf,
    pub source: PlanSource,
}

/// Result of writing and pushing `plan.toml` to a hidden Git ref.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PushResult {
    pub remote: String,
    pub ref_name: String,
    pub commit: String,
    pub changed: bool,
}

/// Result of fetching a hidden Git ref into local `plan.toml`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PullResult {
    pub remote: String,
    pub ref_name: String,
    pub commit: String,
    pub path: PathBuf,
}

/// Resolve `plan.toml`: explicit `--plan` > repo-root `graft.toml` > `<git-common-dir>/graft/plan.toml`.
pub fn resolve_plan_location(ctx: &RepoContext, explicit_plan: Option<&Path>) -> PlanLocation {
    if let Some(path) = explicit_plan {
        return PlanLocation {
            path: path.to_path_buf(),
            source: PlanSource::Explicit,
        };
    }
    let repo_file = ctx.repo_root.join("graft.toml");
    if repo_file.is_file() {
        return PlanLocation {
            path: repo_file,
            source: PlanSource::RepoTracked,
        };
    }
    PlanLocation {
        path: ctx.git_common_dir.join("graft").join("plan.toml"),
        source: PlanSource::CommonDir,
    }
}

/// Write `plan_bytes` into a single-file commit stored under hidden `ref_name` (idempotent).
pub fn write_plan_ref(
    ctx: &RepoContext,
    ref_name: &str,
    plan_bytes: &[u8],
    message: &str,
) -> Result<(String, bool), GitError> {
    let blob_oid = run_git_stdin(
        &ctx.repo_root,
        &["hash-object", "-w", "--stdin"],
        plan_bytes,
    )?
    .stdout_trimmed()?;
    let tree_entry = format!("100644 blob {blob_oid}\tplan.toml\n");
    let tree_oid =
        run_git_stdin(&ctx.repo_root, &["mktree"], tree_entry.as_bytes())?.stdout_trimmed()?;

    let existing = run_git_raw(&ctx.repo_root, &["rev-parse", "--verify", ref_name], None)?;
    let parent_commit = if existing.success() {
        let oid = existing.stdout_trimmed()?;
        let old_tree = run_git(
            &ctx.repo_root,
            &["rev-parse", "--verify", &format!("{oid}^{{tree}}")],
        )?
        .stdout_trimmed()?;
        if old_tree == tree_oid {
            return Ok((oid, false));
        }
        Some(oid)
    } else {
        None
    };

    let has_author = run_git_raw(&ctx.repo_root, &["var", "GIT_AUTHOR_IDENT"], None)?.success();
    let has_committer =
        run_git_raw(&ctx.repo_root, &["var", "GIT_COMMITTER_IDENT"], None)?.success();
    let mut args = Vec::with_capacity(9);
    if !has_author || !has_committer {
        args.extend_from_slice(&["-c", "user.name=graft", "-c", "user.email=graft@localhost"]);
    }
    args.extend_from_slice(&["commit-tree", &tree_oid]);
    if let Some(ref parent) = parent_commit {
        args.extend_from_slice(&["-p", parent]);
    }
    args.extend_from_slice(&["-m", message]);
    let commit_oid = run_git(&ctx.repo_root, &args)?.stdout_trimmed()?;

    run_git(&ctx.repo_root, &["update-ref", ref_name, &commit_oid])?;
    Ok((commit_oid, true))
}

/// Read `plan.toml` directly from a hidden Git ref without touching the working tree.
pub fn read_plan_ref(ctx: &RepoContext, ref_name: &str) -> Result<String, GitError> {
    let spec = format!("{ref_name}:plan.toml");
    let out = run_git(&ctx.repo_root, &["show", &spec])?;
    Ok(String::from_utf8(out.stdout)?)
}

/// Write local `plan_bytes` to `ref_name` and push it to `remote`.
pub fn push_plan_ref(
    ctx: &RepoContext,
    remote: &str,
    ref_name: &str,
    plan_bytes: &[u8],
    message: &str,
) -> Result<PushResult, GitError> {
    let (commit, changed) = write_plan_ref(ctx, ref_name, plan_bytes, message)?;
    let refspec = format!("{ref_name}:{ref_name}");
    let out = run_git_raw(&ctx.repo_root, &["push", remote, &refspec], None)?;
    if !out.success() {
        let lower = out.stderr.to_lowercase();
        if lower.contains("prohibited")
            || lower.contains("deny updating")
            || lower.contains("not permitted")
            || lower.contains("protected")
            || lower.contains("permission")
            || lower.contains("hook declined")
        {
            return Err(GitError::HiddenRefRejected {
                remote: remote.to_string(),
                ref_name: ref_name.to_string(),
                detail: out.stderr,
            });
        }
        return Err(GitError::CommandFailed {
            args: format!("push {remote} {refspec}"),
            code: out.status,
            stderr: out.stderr,
        });
    }
    Ok(PushResult {
        remote: remote.to_string(),
        ref_name: ref_name.to_string(),
        commit,
        changed,
    })
}

/// Fetch hidden `ref_name` from `remote` and materialize `plan.toml` to `dest_path`.
pub fn pull_plan_ref(
    ctx: &RepoContext,
    remote: &str,
    ref_name: &str,
    dest_path: &Path,
    force: bool,
) -> Result<PullResult, GitError> {
    let refspec = if force {
        format!("+{ref_name}:{ref_name}")
    } else {
        format!("{ref_name}:{ref_name}")
    };
    let out = run_git_raw(&ctx.repo_root, &["fetch", remote, &refspec], None)?;
    if !out.success() {
        let lower = out.stderr.to_lowercase();
        if lower.contains("non-fast-forward") || lower.contains("rejected") {
            return Err(GitError::NonFastForward {
                remote: remote.to_string(),
                ref_name: ref_name.to_string(),
                detail: out.stderr,
            });
        }
        return Err(GitError::CommandFailed {
            args: format!("fetch {remote} {refspec}"),
            code: out.status,
            stderr: out.stderr,
        });
    }
    let commit = run_git(&ctx.repo_root, &["rev-parse", "--verify", ref_name])?.stdout_trimmed()?;
    let contents = read_plan_ref(ctx, ref_name)?;
    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent)?;
    }
    write_atomic(dest_path, contents.as_bytes())?;
    Ok(PullResult {
        remote: remote.to_string(),
        ref_name: ref_name.to_string(),
        commit,
        path: dest_path.to_path_buf(),
    })
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), GitError> {
    let tmp = path.with_extension("toml.tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)?;
    Ok(())
}
