//! `graft` CLI: Git-native multi-worktree CR graph, conflict matrix, and merge planner.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use graft_core::{
    GRAPH_SCHEMA_VERSION, GraphSnapshot, NextReport, PlanConfig, compute_counts, compute_layout,
    compute_next_actions,
};
use graft_git::{
    RepoContext, collect_node_facts, compute_overlaps, init_plan_from_repo, pull_plan_ref,
    push_plan_ref, read_plan_ref, resolve_plan_location,
};
use graft_providers::{apply_overlays, fetch_provider_status};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

const EMBEDDED_UI: &str = include_str!(concat!(env!("OUT_DIR"), "/graft_ui.html"));

#[derive(Parser)]
#[command(
    name = "graft",
    version,
    about = "Git-native multi-worktree CR dependency graph, conflict matrix, and merge planner"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Manage declarative `plan.toml` and hidden `refs/graft/plan` sync.
    Plan {
        #[command(subcommand)]
        action: PlanAction,
    },
    /// Scan local Git facts, compute `merge-tree` conflicts, and query external CR provider.
    Sync {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long)]
        base: Option<String>,
        #[arg(long)]
        plan: Option<PathBuf>,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        no_provider: bool,
        #[arg(long)]
        json: bool,
    },
    /// Infer ready zero-conflict merges, rebase needs, conflicts, and unlocked plans.
    Next {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long)]
        base: Option<String>,
        #[arg(long)]
        plan: Option<PathBuf>,
        #[arg(long)]
        graph: Option<PathBuf>,
        #[arg(long)]
        no_provider: bool,
        #[arg(long)]
        json: bool,
    },
    /// Build a standalone single-file interactive HTML dashboard.
    Build {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long)]
        base: Option<String>,
        #[arg(long)]
        plan: Option<PathBuf>,
        #[arg(long)]
        graph: Option<PathBuf>,
        #[arg(long, default_value = "index.html")]
        out: PathBuf,
        #[arg(long)]
        no_provider: bool,
    },
    /// Serve the interactive CR dependency graph locally.
    Serve {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long)]
        base: Option<String>,
        #[arg(long)]
        plan: Option<PathBuf>,
        #[arg(long)]
        graph: Option<PathBuf>,
        #[arg(long, default_value = "127.0.0.1:4173")]
        bind: String,
        #[arg(long)]
        no_provider: bool,
    },
}

#[derive(Subcommand)]
enum PlanAction {
    /// Discover worktrees/branches ahead of base and write initial `plan.toml`.
    Init {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long)]
        base: Option<String>,
        #[arg(long)]
        plan: Option<PathBuf>,
        #[arg(long)]
        force: bool,
        #[arg(long)]
        json: bool,
    },
    /// Show the resolved `plan.toml` (or read directly from hidden `refs/graft/plan`).
    Show {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long)]
        base: Option<String>,
        #[arg(long)]
        plan: Option<PathBuf>,
        #[arg(long)]
        from_ref: bool,
        #[arg(long)]
        json: bool,
    },
    /// Push local `plan.toml` into the hidden `refs/graft/plan` Git namespace.
    Push {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long)]
        base: Option<String>,
        #[arg(long)]
        plan: Option<PathBuf>,
        #[arg(long)]
        remote: Option<String>,
        #[arg(short = 'm', long, default_value = "update graft plan")]
        message: String,
        #[arg(long)]
        json: bool,
    },
    /// Fetch hidden `refs/graft/plan` into local `<git-common-dir>/graft/plan.toml` (or `--plan`).
    Pull {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long)]
        base: Option<String>,
        #[arg(long)]
        plan: Option<PathBuf>,
        #[arg(long)]
        remote: Option<String>,
        #[arg(long)]
        force: bool,
        #[arg(long)]
        json: bool,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Plan { action } => match action {
            PlanAction::Init {
                repo,
                base,
                plan,
                force,
                json,
            } => cmd_plan_init(&repo, base.as_deref(), plan.as_deref(), force, json),
            PlanAction::Show {
                repo,
                base,
                plan,
                from_ref,
                json,
            } => cmd_plan_show(&repo, base.as_deref(), plan.as_deref(), from_ref, json),
            PlanAction::Push {
                repo,
                base,
                plan,
                remote,
                message,
                json,
            } => cmd_plan_push(
                &repo,
                base.as_deref(),
                plan.as_deref(),
                remote.as_deref(),
                &message,
                json,
            ),
            PlanAction::Pull {
                repo,
                base,
                plan,
                remote,
                force,
                json,
            } => cmd_plan_pull(
                &repo,
                base.as_deref(),
                plan.as_deref(),
                remote.as_deref(),
                force,
                json,
            ),
        },
        Commands::Sync {
            repo,
            base,
            plan,
            out,
            no_provider,
            json,
        } => cmd_sync(
            &repo,
            base.as_deref(),
            plan.as_deref(),
            out.as_deref(),
            no_provider,
            json,
        ),
        Commands::Next {
            repo,
            base,
            plan,
            graph,
            no_provider,
            json,
        } => cmd_next(
            &repo,
            base.as_deref(),
            plan.as_deref(),
            graph.as_deref(),
            no_provider,
            json,
        ),
        Commands::Build {
            repo,
            base,
            plan,
            graph,
            out,
            no_provider,
        } => cmd_build(
            &repo,
            base.as_deref(),
            plan.as_deref(),
            graph.as_deref(),
            &out,
            no_provider,
        ),
        Commands::Serve {
            repo,
            base,
            plan,
            graph,
            bind,
            no_provider,
        } => cmd_serve(
            &repo,
            base.as_deref(),
            plan.as_deref(),
            graph.as_deref(),
            &bind,
            no_provider,
        ),
    }
}

fn cmd_plan_init(
    repo: &Path,
    base: Option<&str>,
    explicit_plan: Option<&Path>,
    force: bool,
    json: bool,
) -> Result<()> {
    let ctx = RepoContext::discover(repo, base)?;
    let loc = resolve_plan_location(&ctx, explicit_plan);
    if loc.path.exists() && !force {
        bail!(
            "plan file `{}` already exists (pass `--force` to overwrite)",
            loc.path.display()
        );
    }
    let plan = init_plan_from_repo(&ctx)?;
    let text = plan.to_toml_string()?;
    if let Some(parent) = loc.path.parent() {
        fs::create_dir_all(parent)?;
    }
    write_atomic(&loc.path, text.as_bytes())?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "path": loc.path,
                "base_ref": ctx.base_ref,
                "nodes": plan.nodes.len(),
                "sync_ref": plan.sync_ref,
            }))?
        );
    } else {
        println!(
            "Initialized {} ({} node(s), base `{}`)",
            loc.path.display(),
            plan.nodes.len(),
            ctx.base_ref
        );
    }
    Ok(())
}

fn cmd_plan_show(
    repo: &Path,
    base: Option<&str>,
    explicit_plan: Option<&Path>,
    from_ref: bool,
    json: bool,
) -> Result<()> {
    let ctx = RepoContext::discover(repo, base)?;
    let text = if from_ref {
        let sync_ref = load_plan_opt(&ctx, explicit_plan)
            .map(|p| p.sync_ref)
            .unwrap_or_else(|| graft_core::DEFAULT_SYNC_REF.to_string());
        read_plan_ref(&ctx, &sync_ref)?
    } else {
        let loc = resolve_plan_location(&ctx, explicit_plan);
        fs::read_to_string(&loc.path)
            .with_context(|| format!("failed to read `{}`", loc.path.display()))?
    };
    if json {
        let plan = PlanConfig::from_toml_str(&text)?;
        println!("{}", serde_json::to_string_pretty(&plan)?);
    } else {
        print!("{text}");
    }
    Ok(())
}

fn cmd_plan_push(
    repo: &Path,
    base: Option<&str>,
    explicit_plan: Option<&Path>,
    remote_override: Option<&str>,
    message: &str,
    json: bool,
) -> Result<()> {
    let ctx = RepoContext::discover(repo, base)?;
    let loc = resolve_plan_location(&ctx, explicit_plan);
    let raw = fs::read_to_string(&loc.path)
        .with_context(|| format!("failed to read `{}`", loc.path.display()))?;
    let plan = PlanConfig::from_toml_str(&raw)?;
    let remote = remote_override
        .map(String::from)
        .or_else(|| plan.sync_remote.clone())
        .context("no remote specified and `sync_remote` is not set in plan.toml")?;
    let res = push_plan_ref(&ctx, &remote, &plan.sync_ref, raw.as_bytes(), message)?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "remote": res.remote,
                "ref": res.ref_name,
                "commit": res.commit,
                "changed": res.changed,
            }))?
        );
    } else {
        println!(
            "Pushed `{}` to `{}` `{}` ({}{})",
            loc.path.display(),
            res.remote,
            res.ref_name,
            &res.commit[..res.commit.len().min(10)],
            if res.changed { "" } else { ", unchanged" }
        );
    }
    Ok(())
}

fn cmd_plan_pull(
    repo: &Path,
    base: Option<&str>,
    explicit_plan: Option<&Path>,
    remote_override: Option<&str>,
    force: bool,
    json: bool,
) -> Result<()> {
    let ctx = RepoContext::discover(repo, base)?;
    let loc = resolve_plan_location(&ctx, explicit_plan);
    let existing = load_plan_opt(&ctx, explicit_plan);
    let remote = remote_override
        .map(String::from)
        .or_else(|| existing.as_ref().and_then(|p| p.sync_remote.clone()))
        .unwrap_or_else(|| "origin".into());
    let sync_ref = existing
        .map(|p| p.sync_ref)
        .unwrap_or_else(|| graft_core::DEFAULT_SYNC_REF.to_string());
    let res = pull_plan_ref(&ctx, &remote, &sync_ref, &loc.path, force)?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "remote": res.remote,
                "ref": res.ref_name,
                "commit": res.commit,
                "path": res.path,
            }))?
        );
    } else {
        println!(
            "Pulled `{}` from `{}` into `{}` ({})",
            res.ref_name,
            res.remote,
            res.path.display(),
            &res.commit[..res.commit.len().min(10)]
        );
    }
    Ok(())
}

fn cmd_sync(
    repo: &Path,
    base: Option<&str>,
    explicit_plan: Option<&Path>,
    out: Option<&Path>,
    no_provider: bool,
    json: bool,
) -> Result<()> {
    let snapshot = build_snapshot(repo, base, explicit_plan, no_provider)?;
    let encoded = serde_json::to_string_pretty(&snapshot)?;
    if let Some(out_path) = out {
        if let Some(parent) = out_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        write_atomic(out_path, encoded.as_bytes())?;
    }
    if json || out.is_none() {
        println!("{encoded}");
    } else if let Some(out_path) = out {
        println!(
            "Synced {} node(s), {} overlap(s) ({} conflict(s)), {} ready -> {}",
            snapshot.counts.total,
            snapshot.overlaps.len(),
            snapshot.counts.conflict_pairs,
            snapshot.counts.ready_zero_conflict,
            out_path.display()
        );
    }
    Ok(())
}

fn cmd_next(
    repo: &Path,
    base: Option<&str>,
    explicit_plan: Option<&Path>,
    graph_path: Option<&Path>,
    no_provider: bool,
    json: bool,
) -> Result<()> {
    let snapshot = load_or_build_snapshot(repo, base, explicit_plan, graph_path, no_provider)?;
    let report = snapshot
        .next
        .clone()
        .unwrap_or_else(|| compute_next_actions(&snapshot));
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print_next_report(&report);
    }
    Ok(())
}

fn cmd_build(
    repo: &Path,
    base: Option<&str>,
    explicit_plan: Option<&Path>,
    graph_path: Option<&Path>,
    out: &Path,
    no_provider: bool,
) -> Result<()> {
    let snapshot = load_or_build_snapshot(repo, base, explicit_plan, graph_path, no_provider)?;
    let html = render_single_file_html(&snapshot)?;
    if let Some(parent) = out.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    write_atomic(out, html.as_bytes())?;
    println!(
        "Built dashboard HTML -> {} ({} bytes)",
        out.display(),
        html.len()
    );
    Ok(())
}

fn cmd_serve(
    repo: &Path,
    base: Option<&str>,
    explicit_plan: Option<&Path>,
    graph_path: Option<&Path>,
    bind: &str,
    no_provider: bool,
) -> Result<()> {
    let listener = TcpListener::bind(bind).with_context(|| format!("failed to bind {bind}"))?;
    println!("Serving Graft dashboard at http://{bind}/ (Ctrl-C to stop)");

    for stream in listener.incoming() {
        let Ok(mut stream) = stream else {
            continue;
        };
        let mut reader = BufReader::new(match stream.try_clone() {
            Ok(s) => s,
            Err(_) => continue,
        });
        let mut request_line = String::new();
        if reader.read_line(&mut request_line).is_err() {
            continue;
        }
        let path = request_line.split_whitespace().nth(1).unwrap_or("/");
        if path.starts_with("/api/graph.json") {
            match load_or_build_snapshot(repo, base, explicit_plan, graph_path, no_provider)
                .and_then(|s| Ok(serde_json::to_vec(&s)?))
            {
                Ok(body) => {
                    let _ = write_http(
                        &mut stream,
                        "200 OK",
                        "application/json; charset=utf-8",
                        &body,
                    );
                }
                Err(err) => {
                    let body = serde_json::json!({ "error": err.to_string() })
                        .to_string()
                        .into_bytes();
                    let _ = write_http(
                        &mut stream,
                        "500 Internal Server Error",
                        "application/json; charset=utf-8",
                        &body,
                    );
                }
            }
        } else {
            let _ = write_http(
                &mut stream,
                "200 OK",
                "text/html; charset=utf-8",
                EMBEDDED_UI.as_bytes(),
            );
        }
    }
    Ok(())
}

fn write_http(
    stream: &mut impl Write,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)
}

fn load_plan_opt(ctx: &RepoContext, explicit_plan: Option<&Path>) -> Option<PlanConfig> {
    let loc = resolve_plan_location(ctx, explicit_plan);
    let raw = fs::read_to_string(loc.path).ok()?;
    PlanConfig::from_toml_str(&raw).ok()
}

fn load_or_build_snapshot(
    repo: &Path,
    base: Option<&str>,
    explicit_plan: Option<&Path>,
    graph_path: Option<&Path>,
    no_provider: bool,
) -> Result<GraphSnapshot> {
    if let Some(path) = graph_path {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("failed to read graph file `{}`", path.display()))?;
        return Ok(serde_json::from_str(&raw)?);
    }
    build_snapshot(repo, base, explicit_plan, no_provider)
}

fn build_snapshot(
    repo: &Path,
    base_override: Option<&str>,
    explicit_plan: Option<&Path>,
    no_provider: bool,
) -> Result<GraphSnapshot> {
    // Peek plan first to honor its configured base_ref when CLI --base is omitted.
    let initial_ctx = RepoContext::discover(repo, base_override)?;
    let loc = resolve_plan_location(&initial_ctx, explicit_plan);
    let raw = fs::read_to_string(&loc.path).with_context(|| {
        format!(
            "plan file `{}` not found (run `graft plan init` first)",
            loc.path.display()
        )
    })?;
    let plan = PlanConfig::from_toml_str(&raw)?;
    let ctx = if base_override.is_none()
        && let Some(ref plan_base) = plan.base_ref
    {
        RepoContext::discover(repo, Some(plan_base.as_str()))?
    } else {
        initial_ctx
    };

    let mut nodes = collect_node_facts(&ctx, &plan)?;
    let provider_report = fetch_provider_status(
        &plan.provider,
        &ctx.repo_root,
        &ctx.base_ref,
        &nodes,
        no_provider,
    );
    apply_overlays(&mut nodes, &provider_report.patches);
    let overlaps = compute_overlaps(&ctx.repo_root, &nodes)?;

    let generated_at = OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_else(|_| "unknown".into());
    let mut snapshot = GraphSnapshot {
        schema: GRAPH_SCHEMA_VERSION,
        generated_at,
        repo_root: ctx.repo_root.display().to_string(),
        base_ref: ctx.base_ref,
        base_sha: ctx.base_sha,
        title: plan.title,
        stages: plan.stages,
        tracks: plan.tracks,
        nodes,
        overlaps,
        counts: graft_core::GraphCounts::default(),
        provider_status: provider_report.status,
        layout: None,
        next: None,
    };

    let next = compute_next_actions(&snapshot);
    snapshot.counts = compute_counts(
        &snapshot.nodes,
        &snapshot.overlaps,
        next.ready_zero_conflict.len(),
    );
    snapshot.layout = Some(compute_layout(&snapshot));
    snapshot.next = Some(next);
    Ok(snapshot)
}

fn sanitize_snapshot_for_html(snapshot: &GraphSnapshot) -> GraphSnapshot {
    let mut sanitized = snapshot.clone();
    let raw_root = Path::new(&snapshot.repo_root);
    sanitized.repo_root = raw_root
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "repository".into());

    for node in &mut sanitized.nodes {
        node.worktree = node.worktree.as_deref().and_then(|raw_wt| {
            let wt_path = Path::new(raw_wt);
            if wt_path.is_absolute() {
                if let Ok(rel) = wt_path.strip_prefix(raw_root)
                    && !rel.as_os_str().is_empty()
                {
                    return Some(rel.to_string_lossy().replace('\\', "/"));
                }
                wt_path
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .filter(|s| !s.is_empty())
            } else {
                Some(raw_wt.to_string())
            }
        });
    }
    sanitized
}

fn render_single_file_html(snapshot: &GraphSnapshot) -> Result<String> {
    let sanitized = sanitize_snapshot_for_html(snapshot);
    let raw_json = serde_json::to_string(&sanitized)?;
    let escaped = raw_json.replace("</", "<\\/");
    let script = format!(
        "<script id=\"graft-graph-data\" type=\"application/json\">{escaped}</script></head>"
    );
    if let Some(pos) = EMBEDDED_UI.to_ascii_lowercase().find("</head>") {
        let mut out = String::with_capacity(EMBEDDED_UI.len() + script.len());
        out.push_str(&EMBEDDED_UI[..pos]);
        out.push_str(&script);
        out.push_str(&EMBEDDED_UI[pos + "</head>".len()..]);
        Ok(out)
    } else {
        Ok(format!("{EMBEDDED_UI}\n{script}\n"))
    }
}

fn print_next_report(report: &NextReport) {
    println!(
        "Ready (zero conflict): {}",
        fmt_list(&report.ready_zero_conflict)
    );
    println!("Needs rebase:          {}", fmt_list(&report.needs_rebase));
    println!("Peer conflict pairs:   {}", report.conflict_pairs.len());
    for pair in &report.conflict_pairs {
        println!(
            "  - {} <-> {} (first: {}, {} — files: {})",
            pair.a,
            pair.b,
            pair.recommended_first,
            pair.reason,
            pair.files.join(", ")
        );
    }
    println!(
        "Blocked by deps:       {}",
        fmt_list(&report.blocked_by_deps)
    );
    println!(
        "Unlocked plans:        {}",
        fmt_list(&report.unlocked_plans)
    );
    if !report.actions.is_empty() {
        println!("Actions:");
        for act in &report.actions {
            println!(
                "  [{:?}] {} -> {}: {}",
                act.kind, act.target, act.action, act.reason
            );
        }
    }
}

fn fmt_list(items: &[String]) -> String {
    if items.is_empty() {
        "none".into()
    } else {
        items.join(", ")
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("graft.tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use graft_core::{DiffStat, GraphCounts, GraphNode, NodeStatus, ProviderStatus};

    fn mk_test_node(id: &str, worktree: Option<&str>) -> GraphNode {
        GraphNode {
            id: id.into(),
            title: id.into(),
            track: "core".into(),
            stage: Some("s1".into()),
            row: None,
            status: NodeStatus::Local,
            phase: None,
            branch: Some(format!("feat/{id}")),
            worktree: worktree.map(String::from),
            cr: None,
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
    fn render_html_sanitizes_absolute_host_paths() {
        let snapshot = GraphSnapshot {
            schema: GRAPH_SCHEMA_VERSION,
            generated_at: "2026-12-24T00:00:00Z".into(),
            repo_root: "/home/alice/private/my-repo".into(),
            base_ref: "origin/main".into(),
            base_sha: "abc123".into(),
            title: "Demo".into(),
            stages: vec![],
            tracks: vec![],
            nodes: vec![
                mk_test_node("a", Some("/home/alice/private/my-repo/.worktrees/feat-a")),
                mk_test_node("b", Some("/home/alice/private/wt-b")),
                mk_test_node("c", Some("worktrees/feat-c")),
            ],
            overlaps: vec![],
            counts: GraphCounts::default(),
            provider_status: ProviderStatus::default(),
            layout: None,
            next: None,
        };

        let html = render_single_file_html(&snapshot).expect("render html");
        assert!(!html.contains("/home/alice/private"));
        assert!(html.contains("\"repo_root\":\"my-repo\""));
        assert!(html.contains("\"worktree\":\".worktrees/feat-a\""));
        assert!(html.contains("\"worktree\":\"wt-b\""));
        assert!(html.contains("\"worktree\":\"worktrees/feat-c\""));
    }
}
