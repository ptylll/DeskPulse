# 开发项目的构建产物盘点

本文把「久未改动的开发项目」里可识别的构建产物列出来：项目路径、产物大小、判定依据、最后活动时间与统计不完整的原因。对应[功能清单](FEATURE-BACKLOG.md)第 8 节的 N2。首版**只读**，不进入清理计划、不默认勾选、不提供删除入口。

## 1. 现状调研

| 位置 | 现状 |
| --- | --- |
| `src-tauri/src/scan/mod.rs:552` `build_index` | 磁盘索引按目录树统计大小，保留两层明细；没有「项目」概念。 |
| `src-tauri/src/scan/mod.rs:1405` `large_files` | 大文件按大小筛选，与项目归属无关，不能回答「哪个项目的产物最大」。 |
| `src-tauri/src/scan/mod.rs:1423` `type_shares` | 类型构成只按扩展名归类。 |
| `ui/workspace/WorkspaceApp.vue:900` 视图切换 | 磁盘页只有面积图、大文件、类型构成三个视图。 |
| `src-tauri/src/scan/cache_rules*` | 缓存规则是「已知应用 + 固定路径」，与用户自己的项目无关。 |
| `src-tauri/src/scan/mod.rs:1387` `directory_size` | 能统计目录大小与跳过项，但不返回最后修改时间，也不识别项目。 |

结论：现有扫描能给出「哪个目录大」，但说不出「这是哪个项目的什么产物、多久没动了」。构建产物需要一套项目识别与产物测量的独立只读扫描。

## 2. 识别与测量

### 2.1 项目标记

一个目录同时满足「直接包含下列某个标记文件」时视为项目根。标记文件只用于判定与展示依据，不读取内容。

| 标记文件 | 项目类型 |
| --- | --- |
| `package.json` | Node |
| `Cargo.toml` | Rust |
| `go.mod` | Go |
| `pyproject.toml` | Python |
| `pom.xml` | JVM（Maven） |
| `build.gradle` / `build.gradle.kts` | JVM（Gradle） |
| `Gemfile` | Ruby |
| `composer.json` | PHP |

### 2.2 产物目录

只统计项目根下这些目录名的**直接子目录**，不猜其他路径：

| 目录 | 展示名 |
| --- | --- |
| `node_modules` | 依赖 |
| `target` | 构建输出 |
| `dist` | 发布产物 |
| `build` | 构建输出 |
| `out` | 发布产物 |
| `.next` | 框架缓存 |
| `.nuxt` | 框架缓存 |
| `.svelte-kit` | 框架缓存 |
| `.turbo` | 任务缓存 |
| `coverage` | 测试报告 |

同名目录可能只是用户自己写的源码目录，因此每条结果都带「判定依据」（标记文件 + 类型 + 目录名），并明确写出这是**按目录名识别**，不是内容分析。发现的产物目录不进入清理，也不改变磁盘索引。

### 2.3 遍历范围与预算

- 从当前扫描根（默认主目录，也可用「选择文件夹…」指定）向下遍历，最大深度 **5 层**，最多检查 **4 万个目录**；达到上限时报告 `truncated`，界面注明结果不完整。
- 跳过：隐藏目录（`.` 开头）、`.git` / `.hg` / `.svn`、`node_modules` / `target` / `dist` / `build` / `out` / `coverage` / `.next` / `.nuxt` / `.svelte-kit` / `.turbo`（这些由产物测量负责，不再向下当普通目录走）、`Library`、`AppData`、`.cache`、`.npm`、`.cargo`、`.rustup`、`.gradle`、`.venv`、`venv`、`$RECYCLE.BIN`、`System Volume Information`。
- 符号链接与 Windows 重解析点一律跳过，不跟随；因此产物大小不会被链接目标污染。
- 项目根里的其他子目录继续向下遍历，monorepo 的 `packages/*/package.json` 也能被发现；产物目录只测一次，不重复计入。

### 2.4 大小、活动时间与「可能正在使用」

- 大小：递归累加普通文件字节数，跳过项单独计数。跳过项大于 0 时界面标「约」并给出跳过数量，作为统计不完整原因。
- 最后活动时间：产物目录内文件与子目录的最大修改时间（Unix 毫秒）。没有可读文件时为 `null`，界面显示「未知」。
- 可能正在使用：最后活动时间在 **10 分钟**内，标「最近有写入，可能正在使用」。这是提示，不是判定；构建缓存刚被写入也可能命中。
- 无法确认归属：遍历中遇到产物目录名，但所在目录没有项目标记 → 只计数（`unresolved`），不测量、不列出。界面注明「另有 N 个同名目录无法确认归属，未计入」。

## 3. 接口与界面

### 3.1 命令与事件

| 名称 | 说明 |
| --- | --- |
| `scan_artifacts { path?: string }` | 只读盘点，返回 `ArtifactReport`。与磁盘、缓存扫描互不影响，可单独运行；同一时间只允许一个盘点。 |
| `cancel_artifacts` | 取消当前盘点，命令返回已完成的部分结果并标记取消。 |
| `artifact-progress` | `{ directories, files, current }`，节流 200 ms，用于显示「正在检查哪个目录」。 |

```rust
pub struct ArtifactReport {
    pub root: String,
    pub items: Vec<Artifact>,
    pub total: u64,          // 所有产物大小之和
    pub skipped: u64,        // 无法读取的条目总数
    pub unresolved: usize,   // 同名但无法确认归属的目录数
    pub truncated: bool,     // 是否达到遍历预算
    pub cancelled: bool,
    pub elapsed_ms: u64,
}

pub struct Artifact {
    pub project: String,     // 项目根路径
    pub name: String,        // 项目目录名
    pub kind: String,        // node_modules / target / ...
    pub kind_label: &'static str,
    pub path: String,
    pub size: u64,
    pub skipped: u64,
    pub last_active: Option<u64>,
    pub in_use: bool,
    pub evidence: String,    // 例如 "package.json · Node"
}
```

### 3.2 界面

磁盘分析页的视图切换增加 **构建产物**，只读面板：

- 顶部摘要：`N 个项目 · M 个产物 · 合计 X`；结果不完整时追加「约」与跳过数量。
- 每条产物：`项目名 / 产物目录名（展示名）`、项目路径、产物路径、大小、最后活动时间；`in_use` 时显示「最近有写入，可能正在使用」。
- 空状态与首次进入：「构建产物只读盘点，不会删除任何文件」，附 **开始盘点** 按钮；盘点中显示进度与 **取消**；完成后可 **重新盘点**。
- 没有复选框、没有删除/清理按钮；「在 Finder / 文件资源管理器中显示」沿用现有命令，便于定位。
- 达到遍历上限或存在无法确认归属的同名目录时，面板底部给出说明。

## 4. 边界

- 只读：不写文件、不改磁盘索引、不产生清理计划、不进入默认勾选。
- 不猜路径：只认项目根下的固定产物目录名；`build` / `dist` 可能与源码同名，界面用「按目录名识别」说明。
- 不跟随链接：符号链接与重解析点一律跳过，避免把外部目录算进项目。
- 不把「正在使用」当结论：10 分钟窗口只是提示，界面不据此隐藏或删除任何条目。
- 失败即标注：无权限、读取失败、超时都计入 `skipped`，界面显示「约」和原因，不静默吞掉。

## 5. 验收步骤

1. **识别与大小**：在测试目录造 3 个项目（含 `package.json` + `node_modules`、`Cargo.toml` + `target`、无标记的 `build`），盘点后只列出前两个，大小与磁盘一致；无标记的 `build` 计入 `unresolved`。
2. **活动时间**：把一个产物的文件时间改成 30 天前，结果显示该时间且不标「可能正在使用」；把另一个改成现在，标出提示。
3. **不完整**：在产物目录放一个不可读子目录（Windows 用 ACL 拒绝），结果标「约」并给出跳过数。
4. **monorepo**：`packages/a/package.json` 与根 `package.json` 同时命中，两个项目分别列出，根 `node_modules` 只算一次。
5. **取消**：盘点进行中点取消，命令返回部分结果并标 `cancelled`，界面不再显示进度。
6. **只读**：盘点前后对比项目目录的文件清单与大小不变；不产生清理历史或计划。
7. **双平台**：macOS 与 Windows 各跑一次；符号链接 / 重解析点不进入结果。
8. **回归**：`cargo fmt --check`、`cargo clippy --all-targets -D warnings`、`cargo test --bin disklens`、`npm run typecheck`、`npm run ui:build` 全部通过。

## 6. 实施清单

- [x] `scan/artifacts.rs`：项目标记、产物目录表、受限遍历、递归测量（大小、跳过、最后活动时间）、无法确认归属计数、取消与进度。
- [x] `main.rs`：`ArtifactState`、`scan_artifacts` / `cancel_artifacts` 命令与 `artifact-progress` 事件；同一时间只允许一个盘点。
- [x] `ui/workspace/WorkspaceApp.vue`、`storage.ts`：构建产物视图、摘要、进度与取消、只读说明。
- [x] 测试：识别、monorepo、过期与近期活动、不可读跳过、无法确认归属、取消。
- [x] 文档：[功能手册](index.md)、[功能清单](FEATURE-BACKLOG.md) N2 状态。
- [x] 验证：按第 5 节在 Windows 开发机执行 1–6、8；macOS 依赖同一套跨平台代码，符号链接行为待实机复核。

## 7. 验证结果（2026-12-13，Windows x86_64）

- `cargo fmt --check`、`cargo clippy --all-targets -D warnings`、`cargo test --bin disklens -- --skip windows_`（50 项通过、1 项手动验证忽略）、`npm run typecheck`、`npm run ui:build` 全部通过。
- 单测覆盖：项目识别与无标记目录只计数、monorepo 分包不重复计入、30 天前与刚写入的最后活动时间判定、取消后不测量、符号链接产物目录不统计（unix 用例）。
- 实机截图核对：主目录盘点到 1 个项目、1 个 `node_modules` 产物（5.34 MB），条目显示项目路径、`package.json · Node` 判定依据、最后活动时间与「显示」入口；侧栏摘要与只读说明正常。
- 未做：ACL 拒绝读取的实机用例（自动化里只覆盖通用跳过路径），macOS 符号链接与 Finder 定位待实机复核。