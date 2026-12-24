use std::fs;
use std::path::Path;
use std::process::Command;

use graft_core::plan::{
    DEFAULT_SYNC_REF, NodeSpec, NodeStatus, PLAN_SCHEMA_VERSION, PlanConfig, ProviderConfig,
    StageSpec, TrackKind, TrackSpec,
};
use graft_git::{
    RepoContext, collect_node_facts, compute_overlaps, init_plan_from_repo, pull_plan_ref,
    push_plan_ref,
};
use tempfile::TempDir;

fn git(cwd: &Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .status()
        .expect("git spawn");
    assert!(status.success(), "git {args:?} failed in {}", cwd.display());
}

fn git_stdout(cwd: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .output()
        .expect("git output");
    assert!(out.status.success(), "git {args:?} failed");
    String::from_utf8(out.stdout).unwrap()
}

fn make_base_repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    git(dir.path(), &["init", "-b", "main"]);
    let content = (1..=20)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    fs::write(dir.path().join("shared.txt"), content).unwrap();
    git(dir.path(), &["add", "shared.txt"]);
    git(dir.path(), &["commit", "-m", "initial"]);
    dir
}

fn make_plan(base_ref: &str, wt_a: &Path, wt_b: &Path) -> PlanConfig {
    PlanConfig {
        schema: PLAN_SCHEMA_VERSION,
        title: "Test".into(),
        base_ref: Some(base_ref.into()),
        sync_remote: Some("origin".into()),
        sync_ref: DEFAULT_SYNC_REF.into(),
        provider: ProviderConfig::default(),
        stages: vec![StageSpec {
            id: "l1".into(),
            title: "L1".into(),
            sub: String::new(),
            preview: false,
        }],
        tracks: vec![TrackSpec {
            id: "core".into(),
            label: "Core".into(),
            short: None,
            kind: TrackKind::Lane,
            sub: String::new(),
        }],
        nodes: vec![
            NodeSpec {
                id: "a".into(),
                title: "A".into(),
                track: "core".into(),
                stage: Some("l1".into()),
                row: None,
                status: NodeStatus::Cr,
                branch: Some("feat/a".into()),
                worktree: Some(wt_a.display().to_string()),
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
                track: "core".into(),
                stage: Some("l1".into()),
                row: None,
                status: NodeStatus::Cr,
                branch: Some("feat/b".into()),
                worktree: Some(wt_b.display().to_string()),
                cr: None,
                url: None,
                phase: None,
                deps: vec![],
                summary: String::new(),
                order_note: String::new(),
            },
        ],
    }
}

#[test]
fn detects_non_conflicting_file_overlap() {
    let repo = make_base_repo();
    let wt_root = TempDir::new().unwrap();
    let wt_a = wt_root.path().join("wt-a");
    let wt_b = wt_root.path().join("wt-b");
    git(
        repo.path(),
        &[
            "worktree",
            "add",
            "-b",
            "feat/a",
            wt_a.to_str().unwrap(),
            "main",
        ],
    );
    git(
        repo.path(),
        &[
            "worktree",
            "add",
            "-b",
            "feat/b",
            wt_b.to_str().unwrap(),
            "main",
        ],
    );

    let text_a = fs::read_to_string(wt_a.join("shared.txt"))
        .unwrap()
        .replace("line 1\n", "line 1 from A\n");
    fs::write(wt_a.join("shared.txt"), text_a).unwrap();
    git(&wt_a, &["add", "shared.txt"]);
    git(&wt_a, &["commit", "-m", "edit top"]);

    let text_b = fs::read_to_string(wt_b.join("shared.txt"))
        .unwrap()
        .replace("line 20\n", "line 20 from B\n");
    fs::write(wt_b.join("shared.txt"), text_b).unwrap();
    git(&wt_b, &["add", "shared.txt"]);
    git(&wt_b, &["commit", "-m", "edit bottom"]);

    let ctx = RepoContext::discover(repo.path(), Some("main")).unwrap();
    let plan = make_plan("main", &wt_a, &wt_b);
    let nodes = collect_node_facts(&ctx, &plan).unwrap();
    let overlaps = compute_overlaps(&ctx.repo_root, &nodes).unwrap();

    assert_eq!(overlaps.len(), 1);
    assert_eq!(overlaps[0].count, 1);
    assert!(!overlaps[0].conflict, "disjoint hunks should merge cleanly");
    assert!(overlaps[0].conflict_files.is_empty());
}

#[test]
fn detects_true_merge_tree_conflict() {
    let repo = make_base_repo();
    let wt_root = TempDir::new().unwrap();
    let wt_a = wt_root.path().join("wt-a");
    let wt_b = wt_root.path().join("wt-b");
    git(
        repo.path(),
        &[
            "worktree",
            "add",
            "-b",
            "feat/a",
            wt_a.to_str().unwrap(),
            "main",
        ],
    );
    git(
        repo.path(),
        &[
            "worktree",
            "add",
            "-b",
            "feat/b",
            wt_b.to_str().unwrap(),
            "main",
        ],
    );

    let text_a = fs::read_to_string(wt_a.join("shared.txt"))
        .unwrap()
        .replace("line 10\n", "line 10 from A\n");
    fs::write(wt_a.join("shared.txt"), text_a).unwrap();
    git(&wt_a, &["add", "shared.txt"]);
    git(&wt_a, &["commit", "-m", "edit line 10 A"]);

    let text_b = fs::read_to_string(wt_b.join("shared.txt"))
        .unwrap()
        .replace("line 10\n", "line 10 from B\n");
    fs::write(wt_b.join("shared.txt"), text_b).unwrap();
    git(&wt_b, &["add", "shared.txt"]);
    git(&wt_b, &["commit", "-m", "edit line 10 B"]);

    let ctx = RepoContext::discover(repo.path(), Some("main")).unwrap();
    let plan = make_plan("main", &wt_a, &wt_b);
    let nodes = collect_node_facts(&ctx, &plan).unwrap();
    let overlaps = compute_overlaps(&ctx.repo_root, &nodes).unwrap();

    assert_eq!(overlaps.len(), 1);
    assert!(overlaps[0].conflict, "same-line edit must conflict");
    assert_eq!(overlaps[0].conflict_files, vec!["shared.txt"]);
    assert!(overlaps[0].graph);
}

#[test]
fn hidden_plan_ref_round_trips_without_visible_branch() {
    let bare = TempDir::new().unwrap();
    git(bare.path(), &["init", "--bare", "-b", "main"]);

    let clone_a_dir = TempDir::new().unwrap();
    let repo_a = make_base_repo();
    git(
        repo_a.path(),
        &["remote", "add", "origin", bare.path().to_str().unwrap()],
    );
    git(repo_a.path(), &["push", "-u", "origin", "main"]);

    let clone_b = clone_a_dir.path().join("clone-b");
    git(
        clone_a_dir.path(),
        &[
            "clone",
            bare.path().to_str().unwrap(),
            clone_b.to_str().unwrap(),
        ],
    );

    let ctx_a = RepoContext::discover(repo_a.path(), Some("main")).unwrap();
    let plan_bytes = b"schema = 1\ntitle = \"Hidden Plan\"\n";
    let push = push_plan_ref(&ctx_a, "origin", DEFAULT_SYNC_REF, plan_bytes, "save plan").unwrap();
    assert!(push.changed);

    // Push again with identical content -> idempotent.
    let push2 = push_plan_ref(&ctx_a, "origin", DEFAULT_SYNC_REF, plan_bytes, "noop").unwrap();
    assert!(!push2.changed);
    assert_eq!(push.commit, push2.commit);

    let ctx_b = RepoContext::discover(&clone_b, Some("origin/main")).unwrap();
    let dest = ctx_b.git_common_dir.join("graft").join("plan.toml");
    let pull = pull_plan_ref(&ctx_b, "origin", DEFAULT_SYNC_REF, &dest, false).unwrap();
    assert_eq!(pull.commit, push.commit);
    assert_eq!(fs::read(&dest).unwrap(), plan_bytes);

    // Hidden ref must never appear as a branch.
    let branches = git_stdout(&clone_b, &["branch", "-a"]);
    assert!(
        !branches.contains("graft"),
        "hidden ref leaked into branches: {branches}"
    );
    let bare_branches = git_stdout(bare.path(), &["branch", "-a"]);
    assert!(
        !bare_branches.contains("graft"),
        "hidden ref leaked on bare remote: {bare_branches}"
    );
}

#[test]
fn init_plan_omits_absolute_worktree_paths() {
    let repo = make_base_repo();
    let wt_root = TempDir::new().unwrap();
    let wt_a = wt_root.path().join("wt-a");
    git(
        repo.path(),
        &[
            "worktree",
            "add",
            "-b",
            "feat/a",
            wt_a.to_str().unwrap(),
            "main",
        ],
    );
    fs::write(wt_a.join("dirty.txt"), "wip\n").unwrap();

    let ctx = RepoContext::discover(repo.path(), Some("main")).unwrap();
    let plan = init_plan_from_repo(&ctx).unwrap();
    let node = plan
        .nodes
        .iter()
        .find(|n| n.branch.as_deref() == Some("feat/a"))
        .expect("discovered feat/a node");
    assert_eq!(
        node.worktree, None,
        "named branch must not persist abs path"
    );

    let facts = collect_node_facts(&ctx, &plan).unwrap();
    let fact = facts.iter().find(|n| n.id == node.id).unwrap();
    assert_eq!(fact.dirty_files, 1);
    assert!(fact.sha.as_deref().is_some_and(|s| !s.is_empty()));
}
