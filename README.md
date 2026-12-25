# Graft

Graft 是面向多 Agent / 多分支并行开发的 **Git-native 编排层**：以 `.git/` 为唯一代码事实源，自动扫描 worktree 与分支差异，使用 `git merge-tree --write-tree` 构建真实冲突矩阵，通过自定义隐藏引用 `refs/graft/plan` 同步路线图，并输出 `graft next --json` 合入决策与可导出的 Svelte 5 交互式 DAG 看板。

> 旧版（`v0.1.0`–`v0.6.1`）脱离 `.git/` 的补丁运行时已保留在本地归档分支 `archive/v0-patch-runtime`。当前主线从 `0.0.1` 重新出发。设计说明见 [`docs/DESIGN.md`](docs/DESIGN.md)，方向变更记录见 [`EVOLUTION.md`](EVOLUTION.md)。

## 架构

```text
crates/
├── graft-core/       # TOML schema、图模型、DAG 校验、next_actions 决策核、通用走廊路由
├── graft-git/        # Git 事实采集、merge-tree 冲突矩阵、refs/graft/plan 隐藏引用同步
├── graft-providers/  # 只读 CR 状态适配器（none / github / custom JSON 协议）
└── graft-cli/        # 单二进制入口 + 内嵌 Svelte 5 单文件看板（build / serve）
formal/
└── kernel.sp         # 零依赖 Spore 形式化决策核（分类、优先级、引用/阶段不变量）
web/                  # Svelte 5 + Vite 交互看板（零特判边、支持 2× PNG 导出）
```

## 快速开始

```bash
# 1. 初始化 plan.toml（默认落在 <git-common-dir>/graft/plan.toml，零污染工作区）
graft plan init --base origin/main

# 2. 扫描本地 worktree/分支、计算文件重叠与真冲突、拉取外部 CR 状态
graft sync --out graph.json

# 3. 输出下一步合入/rebase/解锁建议（支持 --json 供 Agent 调用）
graft next --graph graph.json

# 4. 构建单文件交互看板 HTML（可直接用 file:// 打开，支持一键复制 2× PNG）
graft build --graph graph.json --out index.html

# 5. 或启动本地实时服务
graft serve --graph graph.json --bind 127.0.0.1:4173
```

### 隐藏同步路线图（`refs/graft/plan`）

```bash
# 推送到 origin 的隐藏命名空间 refs/graft/plan（不出现在 GitHub Branch UI）
graft plan push -m "update plan"

# 在另一台机器或协作者环境拉取到本地 <git-common-dir>/graft/plan.toml
graft plan pull
```

在限制自定义 ref 写权限的 Gerrit 等仓库中，可在 `plan.toml` 配置伴生远端 `sync_remote`，或仅使用本地 `<git-common-dir>/graft/plan.toml`。

## 本地开发与验证

```bash
just web-build   # 构建 web/dist/index.html 供 graft-cli 内嵌
just formal      # Spore 格式检查 + 依赖类型证明校验 + 单测
just check       # just formal + cargo fmt --check + cargo clippy -D warnings
just test        # cargo test --workspace --all-targets + doc tests
just smoke       # bash tests/cli_smoke.sh
just prek        # uvx prek run --all-files
```
