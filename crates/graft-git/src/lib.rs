//! Git fact collection, parallel `merge-tree` conflict detection, and hidden `refs/graft/plan` sync.

pub mod cmd;
pub mod overlap;
pub mod plan_ref;
pub mod repo;

pub use overlap::{compute_overlaps, merge_tree_check};
pub use plan_ref::{
    PlanLocation, PlanSource, PullResult, PushResult, pull_plan_ref, push_plan_ref, read_plan_ref,
    resolve_plan_location, write_plan_ref,
};
pub use repo::{
    RepoContext, WorktreeInfo, collect_node_facts, init_plan_from_repo, list_worktrees,
};

/// Errors produced by Git subprocess operations.
#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("git command `{args}` failed (exit {code:?}): {stderr}")]
    CommandFailed {
        args: String,
        code: Option<i32>,
        stderr: String,
    },
    #[error("io error running git: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid utf-8 in git output: {0}")]
    Utf8(#[from] std::string::FromUtf8Error),
    #[error(
        "plan sync ref `{ref_name}` rejected by remote `{remote}`: {detail}\nHint: servers such as Gerrit or restricted Git hosts may restrict custom `refs/*` pushes; configure a companion `sync_remote` or keep `plan.toml` local under `<git-common-dir>/graft/plan.toml`."
    )]
    HiddenRefRejected {
        remote: String,
        ref_name: String,
        detail: String,
    },
    #[error(
        "remote ref `{ref_name}` on `{remote}` could not be fast-forwarded (rerun with `--force` to overwrite local copy): {detail}"
    )]
    NonFastForward {
        remote: String,
        ref_name: String,
        detail: String,
    },
    #[error("no base ref could be resolved in `{0}`")]
    NoBaseRef(String),
    #[error("plan file `{0}` does not exist")]
    PlanNotFound(String),
}
