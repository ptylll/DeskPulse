# Windows 应用清理

本文记录把「应用清理」从 macOS 专属能力扩展到 Windows 的调研、方案与验证。范围对齐 [功能清单](FEATURE-BACKLOG.md) 的 F4 与 [下一阶段需求](NEXT-REQUIREMENTS.md) 的 P2「Windows 应用清理」首版：只覆盖少量可重建的已知缓存，按回收站处理，不提供永久删除。

## 1. 现状调研

| 位置 | 现状 |
| --- | --- |
| `src-tauri/src/scan/cache_rules.rs:148`、`:229` | `APPS` 与 `RULES` 的所有相对路径都写成 macOS 布局（`Library/Caches`、`Library/Containers`、`Library/Application Support`），且全部挂在主目录下。 |
| `src-tauri/src/scan/cache_rules.rs:433`、`:512` | 候选展开先拼 `Library/Application Support/<root>`，目录型规则的目标也只接受主目录相对路径，没有「根目录」概念。 |
| `src-tauri/src/scan/mod.rs:945` | `cache_path` 只接受 `(home, relative)`，逐段拒绝符号链接、重解析点与跨卷目录。 |
| `src-tauri/src/scan/mod.rs:941`、`:975` | `directory_identity` 与 `identity` 在 Windows 返回空串，缓存目录在重新扫描前后的身份无法复核，`validates` 形同虚设。 |
| `src-tauri/src/scan/mod.rs:1326` | `running_bundle_ids` 在非 macOS 返回空串，`cache_rules::is_running` 永远为假，「应用正在运行」的保护失效。 |
| `src-tauri/src/scan/guard.rs:27` | 受保护目录与「允许根」都是 macOS 语义（`Library/Keychains`、`.ssh`、`~/Library`），`~/Documents` 等相对路径在 Windows 上同样成立，但 `AppData` 各层没有保护。 |
| `src-tauri/src/scan/guard.rs:73`、`:120` | `allowed_roots` 是主目录 + 用户临时目录；跨卷判定在 Windows 上恒等（`device()` 返回 0），等于没有检查。 |
| `src-tauri/src/main.rs:624`、`:647`、`:678`、`:819` | `trash_cache`、`trash_caches`、`plan_cleanup`、`start_cleanup` 都被 `cfg!(target_os = "macos")` 挡在门外，直接返回「应用缓存清理目前只支持 macOS」。 |
| `src-tauri/src/main.rs:1175` | `open_trash` 只打开 `~/.Trash`。 |
| `src-tauri/src/main.rs:1195` | `has_native_tools` 仅 macOS 为真，`WorkspaceApp.vue:769` 据此隐藏「应用清理」整页。 |
| `ui/workspace/CleanupDialog.vue`、`ui/workspace/WorkspaceApp.vue` | 结果、确认、说明文案里「废纸篓」「Finder」写死，Windows 上对应的是回收站与文件资源管理器。 |

结论：清理的编排（扫描 → 计划 → 二次确认 → 逐项执行 → 历史）、风险分级与默认勾选、守卫与逐项跳过原因都在，缺的是「按平台解析根目录、按平台给出规则、按平台复核身份与卷、再加上回收站与文案」这一层。前端交互本身不用重写。

## 2. 方案

### 2.1 根目录模型

新增 `cache_rules::Root`：

```rust
pub enum Root { Home, LocalAppData, RoamingAppData, Temp }
```

- macOS 只用 `Home`，其余变体解析为空，规则表保持原样；
- Windows 解析 `USERPROFILE`、`LOCALAPPDATA`、`APPDATA`、`TEMP`，都要求存在且是目录。

`scan::Roots` 在扫描开始时解析并 canonicalize 一次，之后 `cache_path(root, relative)` 都从已解析的根出发；`Entry` 里保存 `(Root, PathBuf)` 而不是单个相对路径，`validates` 与执行前的身份复核也走同一个根。

扫描仍然逐段拒绝符号链接与重解析点，并逐段比较卷：macOS 用 `st_dev`，Windows 用卷序列号（`GetVolumePathNameW` + `GetVolumeInformationW`，一次调用，不逐个文件）。

### 2.2 规则表

`cache_rules.rs` 拆成共用部分（分组、风险、`RuleMeta`、`Target { root, relative }`、`Candidate`）与平台部分：

- `scan/cache_rules/macos.rs`：现有 `APPS` / `RULES` 原样迁移，`Target::Fixed` 补上 `Root::Home`；
- `scan/cache_rules/windows.rs`：新增首版规则，只收录「删了会重建、不碰用户数据」的已知缓存。

`is_running` 两端共用前缀匹配：macOS 的输入是 bundle id 列表，Windows 的输入是进程名列表（`chrome` 能匹配 `chrome.exe`）。Windows 的运行中列表用已有的 `sysinfo` 拉取，和状态页进程表同源。

### 2.3 Windows 首版规则

只读与清理走同一张表，风险等级决定默认勾选，`MayLoseData` 一律不默认勾选。

| 分组 | 规则 | 目标（相对根） |
| --- | --- | --- |
| 浏览器缓存 | Chrome / Edge / Firefox | `LOCALAPPDATA\Google\Chrome\User Data\<profile>\{Cache, Code Cache, GPUCache, DawnCache, GrShaderCache, ShaderCache}`；Edge 同理；Firefox `LOCALAPPDATA\Mozilla\Firefox\Profiles\<profile>\cache2` |
| 应用缓存 | VS Code / Cursor / Slack / Discord / Teams / ChatGPT / Claude / Notion / Figma / Obsidian | 各自 `APPDATA` 或 `LOCALAPPDATA` 下的 `Cache`、`Code Cache`、`GPUCache`、`DawnCache`、`CachedData` |
| 更新残留 | Chrome 更新下载、Edge 更新下载 | `LOCALAPPDATA\Google\Update\Download`、`LOCALAPPDATA\Microsoft\EdgeUpdate\Download` |
| 开发工具 | npm / pnpm / Yarn / Cargo / Gradle / Go / pip | `LOCALAPPDATA\npm-cache\_cacache`、`LOCALAPPDATA\pnpm\store`、`LOCALAPPDATA\Yarn\Cache`、`~\.cargo\registry`、`~\.gradle\caches`、`LOCALAPPDATA\go-build`、`LOCALAPPDATA\pip\Cache` |
| 容器与虚拟机 | Docker Desktop | `LOCALAPPDATA\Docker\wsl`（可能丢失数据，不默认勾选） |
| AI 工具 | HuggingFace / Ollama / LM Studio | `~\.cache\huggingface`、`~\.ollama\models`、`~\.lmstudio\models` |
| 需要确认 | 用户临时目录 | `%TEMP%` 下的子目录（只看目录，不逐个动正在使用的临时文件） |
| 系统垃圾 | 崩溃转储 | `LOCALAPPDATA\CrashDumps` |

微信、QQ、Telegram 的聊天文件位于文档目录，属于受保护范围，首版不提供应用数据清理。规则只认明确目录，不用通配符；`%TEMP%` 作为「需要确认」分组列出其直接子目录，默认不勾选，空目录不进列表，正在被占用的文件由 `trash` 返回失败并逐项说明，不回退成删除。扫描会顺带统计空缓存：`bytes == 0` 且没有跳过项的候选不占列表位置，避免临时目录出现成百上千个空项。

### 2.4 身份、卷与守卫

- **目录身份**：Windows 打开目录句柄（`CreateFileW` + `FILE_FLAG_BACKUP_SEMANTICS`），取 `BY_HANDLE_FILE_INFORMATION` 的 `dwVolumeSerialNumber`、`nFileIndexHigh/Low` 组成身份串；macOS 继续用 `dev:ino:ctime:ctime_nsec`。扫描时记录，执行前重新取样比对，任何一项不同都要求重新扫描。
- **跨卷**：`cache_path` 拒绝根与目标不在同一卷；`guard` 的 `CrossDevice` 在 Windows 改用卷序列号判定。
- **重解析点**：`cache_path` 逐段拒绝带 `FILE_ATTRIBUTE_REPARSE_POINT` 的目录，junction、mount point、符号链接都进不来。
- **受保护目录**（Windows）：`Documents`、`Desktop`、`Downloads`、`Pictures`、`Music`、`Videos`、`OneDrive`、`.ssh`、`AppData\Roaming\Microsoft\Windows`、`AppData\Roaming\Microsoft\Crypto`、`AppData\Roaming\Microsoft\Protect`、`AppData\*\Microsoft\Credentials`、`AppData\*\Microsoft\SystemCertificates`；`AppData`、`AppData\Local`、`AppData\Roaming`、`AppData\LocalLow` 作为祖先级保护，不能被当作目标或被其祖先覆盖。
- **回收站不可用**：`trash::delete` 失败按项记录原因（被占用、权限不足、卷不支持），失败项留在列表里，界面显示「未移入回收站」。

### 2.5 执行与统计口径

沿用 macOS 的流程与口径：计划逐项给出 `risk` / `recovery` / `blocked`，用户必须勾选确认高风险项；执行时逐项重新校验身份、运行状态与守卫，结果逐项返回；历史记录保存路径、大小、风险与失败原因。统计仍是「成功移入回收站（废纸篓）的逻辑大小」，不宣称这些字节已立刻释放（N1 另行处理）。

### 2.6 界面

- `has_native_tools` 语义改为「应用清理可用」，两端为真；系统框选、OCR 与窗口截图两端都已可用，硬件传感器两端都尽力读取（读不到显示「—」），见 [Windows 能力](WINDOWS-PARITY.md)。
- 「在 Finder / 文件资源管理器」沿用现有的平台判断；新增 `trashName`（macOS「废纸篓」、Windows「回收站」），结果、确认、说明与历史文案统一引用它。
- 「打开废纸篓」在 Windows 走 `explorer.exe shell:RecycleBinFolder`。

## 3. 边界与异常

- 扫描不完整（权限、超时、跳过项）→ 该项 blocked，不可清理。
- 应用仍在运行 → 该项 blocked；执行前会再读一次运行中进程，已启动的应用当即跳过。
- 目标在扫描后被替换、改成重解析点或换卷 → 身份/卷/重解析点复核失败，逐项跳过。
- 自定义目录仍需先登记，越界或位于受保护目录时 blocked；不因为 Windows 支持清理就放宽允许根。
- 回收站不可用（组策略禁用、可移动卷）→ 该项失败并给出原因，不降级为永久删除。

## 4. 验证计划

| 目的 | 方法 |
| --- | --- |
| 根目录与规则 | Windows 单元测试：`Roots` 从环境变量解析、`Target` 拼接、每条规则至少一个候选、分组覆盖 |
| 守卫 | 受保护目录（文档、桌面、`AppData` 各级）、重解析点目录、跨卷目录均返回对应原因 |
| 身份 | 同一目录两次取样一致；删除重建后身份不同，`validates` 为假 |
| 运行中进程 | 规则名与真实进程名（`chrome.exe`）匹配；大小写不敏感 |
| 端到端 | 临时目录构造假缓存，扫描 → 计划 → 执行（用回收目录替代真实回收站）→ 逐项结果与失败原因 |
| 界面 | `npm run typecheck`、`npm run ui:build`，Windows 实机打开应用清理页核对入口、文案与按钮 |
| 回归 | `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test --bin disklens` |

macOS 侧无法在本机执行原生流程，交付时列出需要实机核对的项目：`Library/Caches` 规则仍能扫描与清理、废纸篓文案与恢复入口、`has_native_tools` 变化后入口仍正常。

## 5. 实施清单

- [x] `src-tauri/src/scan/cache_rules.rs`：`Root`、`Target { root, relative }`、共用类型；平台表拆到 `cache_rules/macos.rs` 与 `cache_rules/windows.rs`
- [x] `src-tauri/src/scan/mod.rs`：`Roots` 解析（环境变量缺失时按标准布局兜底）、`cache_path` / `validates_with` / `Entry.cache_target` 改造、Windows 运行中进程、空缓存不进列表
- [x] `src-tauri/src/scan/win.rs`：卷序列号、目录身份
- [x] `src-tauri/src/scan/guard.rs`：Windows 受保护目录与卷判定
- [x] `src-tauri/src/main.rs`：解除 Windows 门禁、`open_trash`、能力标记
- [x] `ui/shared/platform.ts`、`ui/workspace/*`：回收站文案与入口
- [x] `Cargo.toml`：`windows-sys` 增加 `Win32_Storage_FileSystem`、`Win32_Security`
- [x] `.gitignore`：白名单 `!/docs/WINDOWS-CLEANUP.md`
- [x] `AGENT.md`、`docs/index.md`、`docs/FEATURE-BACKLOG.md`、`docs/NEXT-REQUIREMENTS.md` 同步
- [ ] Windows 实机：勾选实际缓存执行一次清理，确认回收站里可恢复、界面文案与入口正常
- [ ] macOS 实机：确认规则迁移后扫描/清理结果与之前一致

## 6. 验证结果

在 Windows 开发机完成（macOS 侧只能靠 CI 的编译与测试覆盖）：

1. `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`（Windows 目标）、`cargo test --bin disklens`（47 项通过、2 项手动用例忽略）、`npm run typecheck`、`npm run ui:build` 全部通过。
2. 单元测试覆盖：规则表分组与默认勾选、Chromium profile 展开、Firefox 独立 profile 叶子、运行中进程名匹配、根目录解析（含环境变量缺失时回退到 `%USERPROFILE%\AppData`）、`cache_path` 拒绝重解析点与跨卷、Windows 目录身份在删除重建后变化、守卫拒绝文档/桌面/`AppData` 各级、Windows 夹具走完扫描 → 计划 → 执行并逐项给出原因。
3. 真实主目录只读扫描（`cargo test --bin disklens windows_real_cache -- --ignored`）：命中 19 组规则、182 个候选，Chrome 因正在运行全部标记不可清理，npm、Cargo、Gradle、pip、Yarn 命中预期目录，文档与桌面未进入列表。
4. 回收站真实写入尚未执行（自动化里用改名代替），列在人工验收项。
5. PR 的 Checks（Frontend types、Rust formatting、Rust checks (macOS)、Rust checks (Windows)）四个 job 全绿。

macOS 侧需要实机核对：`Library` 规则仍能扫描与清理、废纸篓文案与恢复入口、`has_native_tools` 改为两端为真后入口仍正常、`cargo test` 通过（CI 覆盖编译与测试）。
