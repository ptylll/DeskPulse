# 清理结果的空间语义与恢复入口

本文把「已移入废纸篓／回收站的大小」与「磁盘实际新增可用空间」分开陈述，并让历史记录带上处置方式与恢复入口。对应[功能清单](FEATURE-BACKLOG.md)第 8 节的 N1。

## 1. 现状调研

| 位置 | 现状 |
| --- | --- |
| `src-tauri/src/scan/cleanup.rs:37` `BatchResult` | 只有 `moved`（路径）与 `skipped`，没有大小统计；界面靠扫描行反查 `bytes`。 |
| `src-tauri/src/scan/cleanup.rs:293` `execute_with_custom` | 逐项移动，成功项只 `push(path)`，执行时不算字节。 |
| `src-tauri/src/scan/cleanup.rs:203` `delete_large_files` | 自带 `freed_bytes` 累加，注释已说明「文件仍在废纸篓里占空间」。 |
| `src-tauri/src/main.rs:137` `CleanupOutcome` | 字段 `freed_bytes` 直接发给前端，名字表达了「已释放」但实际是逻辑大小。 |
| `src-tauri/src/main.rs:900` 清理记录 | 用计划项反查 `moved` 求 `freed_bytes`；`skipped` 项不区分「失败」与「不可清理」。 |
| `src-tauri/src/store.rs:20` `CleanupRecord` / `CleanupItem` | 记录路径、大小、风险、成功与否、原因；没有处置方式与恢复说明。版本号 `HISTORY_VERSION = 1`。 |
| `ui/workspace/CleanupDialog.vue:206` | 结果与历史都写「逻辑大小」，底部注释解释「清空后才释放」，但统计与文案混在一起。 |
| `ui/workspace/WorkspaceApp.vue:286`、`:473`、`:682`、`:696` | 状态栏用 `freed_bytes` 拼「逻辑大小」。 |
| `ui/workspace/WorkspaceApp.vue:657` `finishTrash` | 单条清理只显示「已移入废纸篓」，没有大小与恢复说明。 |

结论：数据链路里只有一个数字 `freed_bytes`，它同时被当成「移入回收站的大小」和「释放的空间」使用。界面虽然用注释澄清，但状态栏、历史摘要、单条清理三处仍然只有一句「逻辑大小」，用户容易理解为磁盘已经腾出这么多。历史里也没有处置方式与恢复入口。

## 2. 语义定义

清理后的字节分两种，永远不混算：

| 名称 | 字段 | 含义 | 何时非零 |
| --- | --- | --- | --- |
| 可恢复大小 | `trashed_bytes` | 成功移入废纸篓／回收站条目的逻辑大小之和。文件仍占磁盘空间，但能从废纸篓还原。 | 只要有条目成功移动。 |
| 已释放大小 | `released_bytes` | 确认不再占用磁盘的字节数。 | 只有永久删除，或用户明确确认已清空回收站。 |

统计规则：

1. 只累加真正移动成功的条目；失败、跳过、扫描不完整、应用仍在运行的条目一律不计入。
2. 同一条路径在一次执行里只算一次（沿用现有 `seen` 去重）。
3. 部分成功时，成功项进 `trashed_bytes`，失败项只进 `skipped`，两者互不抵消。
4. 单个数字不再叫 `freed_bytes` 对外暴露；后端事件与命令返回都改用 `trashed_bytes` + `released_bytes`。历史文件里保留旧键 `freed_bytes` 以兼容已有记录，注释与界面统一按「可恢复大小」解释。

首版只有「移入废纸篓／回收站」一种处置方式，所以 `released_bytes` 恒为 0。这不是遗漏，而是事实：清空回收站之前，这些字节没有释放。界面直接写「实际释放 0 B」，并说明何时才会释放。数据结构已给「永久删除」留好位置（见 3.2），等该能力落地时再填充。

## 3. 方案

### 3.1 处置方式与恢复说明

每一条处理结果都带处置方式，历史里逐项保存：

| `disposition` | 含义 | 界面标签 |
| --- | --- | --- |
| `trash` | 移入废纸篓／回收站，可还原 | 可恢复 |
| `purge` | 直接删除，不可恢复。首版不产生此值，仅为后续可重建缓存预留 | 已删除，不可恢复 |

恢复说明沿用计划阶段的 `recovery` 文案（例如「缓存会在下次启动时自动重建」）。`risk = safe` 的缓存额外标注「会自动重建，恢复不是必需」，但**仍然**计入 `trashed_bytes`，不因为「可再生」就当成已释放。

### 3.2 数据结构

```rust
// scan/cleanup.rs
pub struct BatchResult {
    pub moved: Vec<String>,
    pub skipped: Vec<Skipped>,
    pub trashed_bytes: u64,   // 可恢复大小
    pub released_bytes: u64,  // 已释放大小，首版恒为 0
}

// store.rs（历史，键名兼容）
pub struct CleanupItem {
    pub path: String,
    pub size: u64,
    pub risk: String,
    pub ok: bool,
    pub reason: Option<String>,
    #[serde(default = "default_disposition")] pub disposition: String, // trash / purge
    #[serde(default)] pub recovery: String,
}

pub struct CleanupRecord {
    pub finished_at: u64,
    pub items: Vec<CleanupItem>,
    pub succeeded: usize,
    pub failed: usize,
    pub skipped: usize,
    // 内部语义是「可恢复大小」；对外仍用旧键 freed_bytes，升级与回退都能读到
    #[serde(rename = "freed_bytes")] pub trashed_bytes: u64,
    #[serde(default)] pub released_bytes: u64,
}
```

`HISTORY_VERSION` 保持 `1`：`trashed_bytes` 在文件里仍写作 `freed_bytes`，升级与回退两个方向都能读；其余新字段带默认值，旧记录缺失时 `released_bytes` 为 0、`disposition` 回退 `trash`、`recovery` 为空。两侧都不会因为升级而停止写入历史。

### 3.3 界面

| 位置 | 改动 |
| --- | --- |
| 清理结果 | 摘要改为「已移入回收站 N 项 · 可恢复 X」，并单独一行「实际释放 0 B」。底部说明「清空回收站后才真正释放；在文件资源管理器中右键可『还原』」。 |
| 历史摘要 | 「时间 · 成功 N · 失败 M · 可恢复 X · 已释放 Y」。 |
| 历史条目 | 每项显示「可恢复 · 风险等级」或「未移入 · 原因」，并给出恢复说明；`safe` 项附「会自动重建」。 |
| 历史入口 | 历史页底部提供「打开废纸篓／回收站」按钮，沿用既有 `open_trash`（macOS 打开 `~/.Trash`，Windows 打开回收站）。每项保留原路径，便于按名称在回收站里定位。 |
| 状态栏 | 「已移入回收站 N 项 · 可恢复 X（清空后释放）」。 |
| 单条清理 | 返回可恢复大小，状态栏同时给出大小。 |

## 4. 边界

- **不宣称释放**：任何界面位置都不再出现「释放 X」除非 `released_bytes > 0`。首版结论固定为「实际释放 0 B」。
- **不新增永久删除**：首版不提供 `purge` 路径，避免误删；只把字段与标签准备好。
- **恢复入口只到回收站**：不猜回收站内部的重名文件名，也不自动还原。界面给出打开回收站与「还原」的说明，由用户自己确认。
- **历史兼容**：`HISTORY_VERSION` 不变；旧记录缺少的字段按 `trash` / 0 / 空说明处理。
- **统计不完整**：自定义目录在执行时重新统计一次大小，只用于 `trashed_bytes`；读失败时该条按失败跳过，不计入。

## 5. 验收步骤

1. **全部成功**：macOS 与 Windows 各扫描一次，选若干安全缓存清理 → 结果页显示「可恢复 X」「实际释放 0 B」，历史摘要一致，数值等于所选条目大小之和。
2. **部分成功**：勾选一个正在运行应用的缓存与一个普通缓存 → 成功项计入可恢复大小，失败项只出现在「本次跳过」，`trashed_bytes` 不包含失败项。
3. **重复与失败**：传入重复路径，可恢复大小只算一次；全部失败时可恢复大小为 0，界面不出现「已释放」。
4. **旧历史兼容**：构造只有 `freed_bytes` 的旧 `cleanup-history.json` → 历史页正常显示可恢复大小，`已释放` 为 0，展开项标为「可恢复」。
5. **恢复入口**：macOS 点「打开废纸篓」打开 Finder 废纸篓；Windows 点「打开回收站」打开回收站；各项原路径可读。
6. **单条清理**：在大文件页与缓存页各删一项，状态栏出现可恢复大小，不出现「已释放」。
7. **回归**：`cargo fmt --check`、`cargo clippy --all-targets -D warnings`、`cargo test --bin disklens`、`npm run typecheck`、`npm run ui:build` 全部通过。

## 6. 实施清单

- [x] `scan/cleanup.rs`：`BatchResult` 增加 `trashed_bytes` / `released_bytes`；`move_cache` 返回成功大小；`execute_with_custom` 与 `delete_large_files` 累加；自定义目录在执行前统计大小。
- [x] `store.rs`：历史记录与条目增加处置方式、恢复说明、已释放字段，键名兼容旧文件；补兼容性测试。
- [x] `main.rs`：`CleanupOutcome`、清理与删除命令、历史写入改用新字段；`trash_cache` 返回可恢复大小。
- [x] `ui/workspace/storage.ts`、`CleanupDialog.vue`、`WorkspaceApp.vue`：两种统计、处置方式标签、历史恢复入口与状态栏文案。
- [x] 文档：更新 [功能手册](index.md) 清理章节、[功能清单](FEATURE-BACKLOG.md) N1 状态。
- [x] 验证：按第 5 节在 Windows 开发机完成 1、2、3、4、5、6、7；macOS 侧的废纸篓与 Finder 文案沿用既有实现，待实机复核。

## 7. 验证结果（2026-12-13，Windows x86_64）

- `cargo fmt --check`、`cargo clippy --all-targets -D warnings`、`cargo test --bin disklens`（50 项通过、2 项手动验证忽略）、`npm run typecheck`、`npm run ui:build` 全部通过。
- 单测覆盖：部分成功只把成功项计入 `trashed_bytes`、重复路径只算一次、全部失败时为 0、自定义目录计入、大文件删除同样统计、旧历史缺少新字段时回退为 `trash` / 0。
- 界面自检（本机截图核对）：选择页显示「移入回收站后可恢复」；历史页显示「上次清理 · 可恢复 134.22 MB · 已释放 0 B」，展开项标出「可恢复 · 安全 · 自动重建」与「未移入回收站 · 原因」，底部有「打开回收站」按钮；旧格式历史（只有 `freed_bytes`、缺少处置方式与已释放字段）能正常读出。结果页与状态栏文案走同一组字段，未执行真实清理以免移动用户文件。
- 未做：真实回收站还原（自动化仍以避免动用户文件为准），macOS 废纸篓实机复核。