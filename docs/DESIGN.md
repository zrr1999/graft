# Graft 0.0.1 设计说明

Graft 是面向多 Agent / 多分支并行开发的 **Git-native 编排层**：以 `.git/` 为唯一代码事实源，提供声明式 CR 路线图、自动文件重叠与 `git merge-tree` 真冲突矩阵、`next_actions` 合入建议，以及可内嵌/静态导出的 Svelte 5 交互式 DAG 看板。

## 1. 数据与状态的唯一所有者

| 状态域 | 唯一所有者 | 落盘位置 | 写入口 | 失败 / 恢复入口 |
| --- | --- | --- | --- | --- |
| 代码、分支、提交、差异、真冲突 | Git（`.git/`） | 仓库 `.git/` 与各 worktree | 正常 `git` 命令 | 只读采集（`diff --numstat` 与 `merge-tree --write-tree`） |
| 路线图意图（泳道、阶段列、`deps`、`PLAN-*`） | `plan.toml` | `--plan` → 仓根 `graft.toml` → `<git-common-dir>/graft/plan.toml` | 人 / Agent 编辑 | 纯文本，可用 `refs/graft/plan` 同步 |
| 隐藏同步历史 | Git 自定义引用 | `refs/graft/plan`（orphan commit 链） | `graft plan push` | `graft plan pull --force`；ACL 拒绝时退回伴生远端或纯本地 |
| 外部 CR / PR 状态 | 外部平台 | 可选覆盖到 `graph.json` | `graft sync` | 离线/鉴权失败时标 `stale = true` 并保留本地 Git 事实 |
| 图快照与静态看板 | 纯派生输出 | `graph.json` / `index.html` | `graft sync` / `graft build` | 随时重建 |

## 2. `plan.toml` Schema (`schema = 1`)

```toml
schema = 1
title = "Example CR Merge Graph"
base_ref = "origin/main"
sync_remote = "origin"
sync_ref = "refs/graft/plan"

[provider]
kind = "none" # "none" | "github" | "custom"
# command = ["python3", "scripts/custom_provider.py"] # kind = "custom" 时使用

[[stages]]
id = "l1"
title = "L1 · Primitives"
sub = "No upstream blockers"

[[tracks]]
id = "core"
label = "Core"
kind = "lane" # "lane" | "band" | "strip"
sub = "Mainline work"

[[nodes]]
id = "pr-101"
title = "Add feature X"
track = "core"
stage = "l1" # strip 可省略或留空
status = "cr" # "merged" | "cr" | "local" | "preview" | "plan"
branch = "feat/x"
# worktree = "relative/wt/path" # 具名分支默认省略，避免跨机同步泄露本机绝对路径
cr = "101"
deps = []
summary = "One-line summary"
order_note = "Optional merge note"
```

约束校验：
- 所有 `stage.id`、`track.id`、`node.id` 唯一；
- `node.track` 必须存在；`lane`/`band` 节点的 `node.stage` 必须存在；
- `node.deps` 只能引用已声明的节点 ID，且禁止环（错误消息输出完整循环路径）。

## 3. 隐藏引用同步（`refs/graft/plan`）

- 写入路径：`git hash-object -w --stdin` → `git mktree`（仅含 `plan.toml`）→ `git commit-tree` → `git update-ref`，全程零 checkout、零工作树污染。
- 远端托管平台（如 GitHub）不将 `refs/graft/*` 暴露到 Branch 下拉框或默认 `git clone` 视图中。
- 若目标仓库（如 Gerrit 等受限平台）ACL 拒绝自定义 ref 推送，`graft plan push` 会返回明确的伴生 `sync_remote` 配置提示。

## 4. `custom` Provider 协议

当 `[provider].kind = "custom"` 时，`graft sync` 通过子进程启动 `command`，向 `stdin` 发送 JSON：

```json
{
  "repo_root": "/abs/path",
  "base_ref": "origin/main",
  "nodes": [{ "id": "...", "branch": "...", "cr": "...", "status": "..." }]
}
```

从 `stdout` 读取 JSON：

```json
{
  "patches": {
    "pr-101": {
      "status": "cr",
      "ps": "PS3",
      "ci": "success",
      "mergeable": true,
      "url": "https://example.com/cr/101",
      "updated_at": "2026-12-24T12:00:00Z"
    }
  },
  "warnings": []
}
```

子进程非零退出或输出非法 JSON 时，不中断本地 Git 事实产出，仅将 `provider_status.stale = true` 并记录 `warnings`。

## 5. `graph.json` 与前端契约

`GraphSnapshot` 包含 `schema`、`generated_at`、`repo_root`、`base_ref`、`base_sha`、`title`、`stages`、`tracks`、`nodes`、`overlaps`、`counts`、`provider_status`、`layout` 与 `next`。前端（`web/`）直接消费 `layout` 预计算的泳道、列头、节点与走廊 SVG 路径，做到零硬编码节点 ID。`graft build` 在导出单文件 HTML 时默认将 `repo_root` 与绝对 `worktree` 路径脱敏为目录名或相对路径（本地 `graph.json` 仍保留完整路径供 CLI 使用）。

## 6. CLI 命令

- `graft plan init [--force] [--from-ref]` / `show` / `pull [--remote ...] [--force]` / `push [--remote ...] [-m ...]`
- `graft sync [--out <graph.json>] [--no-provider] [--json]`
- `graft next [--graph <graph.json>] [--no-provider] [--json]`
- `graft build [--graph <graph.json>] [--out <index.html>] [--no-provider]`
- `graft serve [--graph <graph.json>] [--bind 127.0.0.1:4173]`

## 7. 形式化决策核（`formal/kernel.sp`）

为保持形式化验证轻量且可纳入常规 CI，项目采用零依赖的 Spore（`v0.0.1-alpha.2`）单文件核 `formal/kernel.sp`（替代旧版 `formal/kernel.lean`），覆盖两类核心不变量：

- **`next_actions` 决策核**：节点状态分类、优先级全序（`NeedsRebase < ReadyZeroConflict < UnlockedPlan < BlockedByDeps / ReadyWithPeerConflict`）、同级真冲突永不标记就绪、串行顺序仲裁（下游数量 → CR 状态 → 变更规模 → 字典序）及 `VerifiedReadyMerge` 精化见证。
- **`plan.toml` 合法性规则**：`sync_ref` 仅允许自定义隐藏命名空间（拒绝 `refs/heads/`、`refs/tags/` 与非 `refs/`），以及 `lane` 轨道必须声明有效 `stage`。

通过 `just formal` 执行 `spore format --check`、`spore check --deny-warnings` 与 `spore test`；该核亦由 `prek` 与 `CI - Static Checks` 自动校验。

## 8. 明确非目标与后续阶段

- 不做语言级构建产物缓存（交由 `sccache`、`ccache`、`uv`、`turbo` 或项目自有驱动）。
- 不接管代码编辑或引入后台写守护进程（`graftd`）。
- 下一阶段（Phase 2）：引入固定槽位工作树池 `graft wt`（`status | acquire | release | prune | gc`），仅管理槽位租约与声明式构建目录保留/回收。
