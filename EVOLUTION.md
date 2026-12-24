# 项目演进

## 初始意图

Graft 最初定位为兼容 Git、但不依赖 Git 的约束感知补丁运行时，核心问题是：
“一组人类或智能体产生的文件修改，什么时候可以被认为是可信 patch？”

[2026-06-02 的首个提交](https://github.com/zrr1999/graft/commit/34ccc690)明确将 `.graft/` 设为唯一事实空间，
拒绝工作区根目录包含 `.git/`，把变更抽象为 `State + Action + ApplicabilityProof -> Application`，
并借助三层存储（`store/{public,private,derived}`）、内容寻址不可变对象和 `graftd` 单写者守护进程管理生命周期。
[2026-06-11 的设计收敛提交](https://github.com/zrr1999/graft/commit/65265725)进一步收紧了无 `main` 视图、
`roto` 约束语言、`formal/kernel.lean` 形式化内核以及 `refs/graft/{facts,blobs,manifests}` 远端存储分区；
Git 仅在显式 `graft patch promote` 时作为外部发布目标出现。

## 2026-12-24

### 触发

脱离 `.git/` 维护独立补丁运行时在实际协作中摩擦过高，日常 IDE、LSP、Git 工作树与 PR/CR 评审流程全部围绕 `.git/` 运转。
同时在多智能体与多 `worktree` 并行开发场景下，真正的痛点集中在：跨 CR 依赖编排、`git merge-tree` 冲突预测、
固定槽位工作树管理以及能直接同步团队的交互式进度图。

### 变化

将旧版补丁运行时（`v0.1.0`–`v0.6.1`）留在本地归档分支 `archive/v0-patch-runtime`，
主干从 `0.0.1` 转型为 Git-native 的多 Worktree / CR 编排工具：

- 以 `.git/` 为唯一代码事实源，移除 `graftd` 守护进程、`roto`、`formal/kernel.lean` 和 13 个旧 crate，收敛为 `graft-core`、`graft-git`、`graft-providers`、`graft-cli` 与内嵌 `web/` Svelte 5 前端；形式化校验改用轻量级零依赖 Spore 核 `formal/kernel.sp`，直接检验 `next_actions` 分类/优先级/平局规则与隐藏引用、轨道阶段不变量。
- 保留并精简两项旧遗产：一是自定义隐藏 Git 引用 `refs/graft/plan` 用于无污染同步 `plan.toml`；二是 `next_actions` 纯函数决策模型（`graft next --json`）面向人类与智能体输出可执行合入建议。
- 新增基于 `git diff --numstat` 与 `git merge-tree --write-tree` 的自动文件重叠及真冲突矩阵，配合 `github` / `custom` 只读 CR 适配器与单文件 HTML / 2× PNG 导出看板。
- 明确边界：不实现语言级通用构建产物缓存（交由 `sccache`、`ccache`、`uv`、`turbo` 或项目自有驱动）；固定槽位工作树池（`graft wt`）规划在下一阶段接入。

### 理由

把 `graft` 收敛到 Git-native 编排层后，可以直接复用现有 Git 生态与鉴权，
同时以最小复杂度解决多 CR 并行协作中的依赖顺序、冲突预警和团队对齐问题。
保留隐藏 `refs/graft/plan` 可以在 GitHub 等托管平台上零污染主干地跨机共享路线图，
而在受限 ACL 的 Gerrit 等托管环境中仍可平滑退化为本地 `<git-common-dir>/graft/plan.toml` 或伴生远端。
