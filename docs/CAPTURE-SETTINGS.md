# 截图快捷键与延时截图设置

本文记录截图快捷键、延时截图和设置面板的实现。保存目录、文件名模板、开机自启、日志与诊断见 [运行时与输出偏好](APP-LIFECYCLE.md)。macOS 可从主窗口右上角的「设置」进入，两端都可从托盘图标的右键菜单进入。

## 1. 现状调研

下列行号对应本次改动前的版本，用于说明问题来源。

### 1.1 全局快捷键

| 位置 | 现状 |
| --- | --- |
| `src-tauri/native/capture.m:70-85` | `dl_register_capture_hotkey` 用 Carbon `RegisterEventHotKey` 固定注册 `kVK_ANSI_X + cmdKey + shiftKey`，即 ⌘⇧X。函数用 `static` 变量保存 `EventHotKeyRef`，再次调用直接返回，无法更换或注销。 |
| `src-tauri/src/capture/mod.rs:490-503` | `shortcut_capture` 回调固定调用 `quick_capture(app, false)`；`setup` 启动时注册一次，把结果写入 `CaptureState.shortcut`。 |
| `src-tauri/src/capture/mod.rs:505` | `capture_shortcut` 命令只返回「是否注册成功」，前端据此显示 ⌘⇧X 或降级文案。 |

结论：快捷键硬编码在原生层，只在启动时注册一次，没有任何配置存储，也没有失败后的用户可见补救路径（只提示「可从菜单栏进入截图」）。

### 1.2 延时截图

| 位置 | 现状 |
| --- | --- |
| `src-tauri/src/capture/mod.rs:152-158` | `read_screen` 里 `delayed` 固定 `Duration::from_secs(3)`。 |
| `src-tauri/src/capture/mod.rs:200-208` | `snapshot_overlay` 的 `PreserveScreen { delayed: true }` 同样固定 3 秒。 |
| `ui/screenshots/CaptureApp.vue:52` | 工作台复选框文案「延时 3 秒」，默认不勾选。 |
| `ui/screenshots/capture-controller.ts:367-409` | 勾选后把 `delayed: true` 传给 `start_capture_overlay` / `capture_screen`；状态文案写死「三秒后抓屏」。 |
| `src-tauri/src/status/mod.rs:417` | 托盘菜单项「延时截图 · 3 秒」，点击即 `quick_capture(app, true)`。 |

结论：3 秒既出现在 Rust 的等待时长，又出现在 Vue 文案和托盘菜单标题里，三处分散且无法调整。

### 1.3 现有入口

| 入口 | 位置 | 行为 |
| --- | --- | --- |
| 全局快捷键 ⌘⇧X | `capture.m` | 直接进入区域选区（不延时） |
| 主窗口「截图」按钮 | `ui/workspace/WorkspaceApp.vue:303` | `start_capture_overlay`，`title` 写死 ⌘⇧X |
| 菜单栏弹窗「截图」按钮 | `ui/monitor/MonitorApp.vue:29` | `start_capture_overlay`，`title` 写死 ⌘⇧X |
| 托盘菜单 | `src-tauri/src/status/mod.rs:410-419` | 「截图工作台」「区域截图」「延时截图 · 3 秒」 |
| 截图工作台 | `ui/screenshots/CaptureApp.vue` | 区域/系统框选/窗口/主屏幕 + 延时复选框 |

入口本身齐全，但没有一处能改快捷键或延时，也没有统一的「设置」入口。

### 1.4 设置存储现状

- 主题与配色保存在前端 `localStorage`（`disklens.theme`、`disklens.palette`，见 `ui/shared/theme.ts`）。
- 截图相关设置必须在本机原生层生效（启动即注册热键、决定等待时长），因此不能只放 `localStorage`：主窗口不打开时也要能读到。方案是把截图设置存成 Rust 侧 JSON 文件，前端通过命令读写。

## 2. 问题清单

1. 快捷键不可改、不可关；冲突时只能提示，不能自选。
2. 延时时长不可调，且 3 秒分散在三处。
3. 托盘菜单标题不能反映实际延时。
4. 各入口文案（`title`、工作台提示）写死 ⌘⇧X 与「3 秒」，设置改完后会与实际不一致。
5. 没有统一的截图设置入口。

## 3. 方案

### 3.1 面板形态

在主窗口内新增 `ui/workspace/SettingsDialog.vue`，用原生 `<dialog>` 实现，和 `ThemeDialog.vue` 结构一致：

- 两端托盘图标的右键菜单都提供「截图设置…」。点击后拉起主窗口并派发 `disklens-open-settings` 事件，由 `WorkspaceApp.vue` 打开对话框。macOS 主窗口也可用「设置 → 截图设置…」打开同一个对话框。菜单结构见 [托盘菜单与主窗口设置入口](TRAY-MENU.md)。
- 面板渲染在主窗口内，使用 `tauri.conf.json` 和 `vite.config.ts` 中已有的主窗口入口。

### 3.2 数据模型

```json
{
  "shortcut": { "enabled": true, "code": "KeyX", "meta": true, "shift": true, "alt": false, "ctrl": false },
  "delay": { "enabled": false, "seconds": 3 }
}
```

- `code` 使用 `KeyboardEvent.code`（如 `KeyX`、`Digit1`、`F5`、`ArrowUp`），由 Rust 映射成 macOS 虚拟键码；只在 macOS 需要映射。
- `enabled: false` 表示全局快捷键关闭，其余字段保留，便于恢复。
- `delay.enabled` 决定截图工作台复选框的默认勾选状态；`delay.seconds` 取值 1–10，默认 3。
- 存储路径：`app_config_dir()/capture-settings.json`。读取失败或字段缺失时回落到默认值，不阻塞启动。

### 3.3 原生层

`src-tauri/native/capture.m` 的热键部分改为可重入：

```c
bool dl_set_capture_hotkey(uint32_t keycode, uint32_t modifiers, void (*callback)(void));
void dl_clear_capture_hotkey(void);
```

- `dl_set_capture_hotkey` 安装一次事件处理器，先 `UnregisterEventHotKey` 旧引用，再注册新组合；注册失败返回 `false`，旧组合保持注销状态，由 Rust 回滚到上一次可用设置。
- `dl_clear_capture_hotkey` 只注销，不卸载事件处理器。
- 修饰键掩码沿用 Carbon：`cmdKey=0x0100`、`shiftKey=0x0200`、`optionKey=0x0800`、`controlKey=0x1000`。
- 键码映射表放在 Rust（`capture/mod.rs`），覆盖字母、数字、F1–F12、方向键、空格与常用符号；未覆盖的键在录入阶段直接拒绝，避免出现「保存成功但按了没反应」。

### 3.4 Rust 设置模块

新增 `src-tauri/src/settings.rs`（跨平台编译）：

| 项 | 说明 |
| --- | --- |
| `CaptureSettings` / `ShortcutSetting` / `DelaySetting` | serde 结构，`Default` 即上面的默认值 |
| `load(app)` | 启动时读取 JSON，失败回落默认值 |
| `store(app, settings)` | 写入 `app_config_dir()`，目录不存在则创建 |
| `capture_settings` | 命令：返回当前设置 |
| `save_capture_shortcut` | 命令：校验 → 注册 → 持久化；注册失败返回「这个组合已被其他应用占用」 |
| `save_capture_delay` | 命令：秒数夹到 1–10 → 更新截图等待时长 → 刷新托盘菜单 → 持久化 |

`read_screen` 与 `snapshot_overlay` 的延迟改读模块内的 `DELAY_SECONDS`（`AtomicU64`，默认 3，范围 1–10），由 `capture::set_delay` 写入，替代写死的 3 秒。`setup` 改为 `capture::setup(app, &settings)`：注册快捷键、写入延时。

两端都编译 `capture`：macOS 用 Carbon 注册热键，Windows 在 `capture/win.rs` 用独立线程加 `RegisterHotKey`；`settings.rs` 在两端的保存流程一致（校验 → 注册 → 失败回滚 → 持久化）。

### 3.5 前端

新增 `ui/shared/capture-settings.ts`：

- 类型与默认值；
- `readCaptureSettings()`（命令失败时返回默认值，保证 Windows 与旧版后端也能开面板）；
- `saveShortcut()` / `saveDelay()`；
- `shortcutLabel(setting)`：macOS 按 `⌘ ⇧ ⌥ ⌃` 顺序拼出 `⌘⇧X`，Windows 拼成 `Ctrl+Shift+X`，键名做可读化（`Digit1→1`、`ArrowUp→↑`、`Space→空格`）；
- 默认组合按平台区分：macOS ⌘⇧X，Windows Ctrl+Shift+X。

`SettingsDialog.vue` 三个分区：

1. **全局快捷键**：当前组合用 `<kbd>` 展示；「更改」进入录制态（`keydown` 捕获，必须含至少一个修饰键，Esc 取消）；「恢复默认」回 ⌘⇧X；「启用」开关。注册失败就地显示后端错误。
2. **延时截图**：`启用延时` 开关（决定工作台默认勾选）+ 秒数输入 1–10；提示托盘「延时截图」菜单项会显示当前秒数。
3. **入口**：只读列出五个入口及说明，帮助用户知道改完之后去哪里用。

`WorkspaceApp.vue`：加「设置」按钮、`SettingsDialog`、`disklens-open-settings` 监听；「截图」按钮 `title` 用当前快捷键文案。Windows 没有 macOS 的下拉菜单，右上角直接放「设置」按钮打开同一个面板，macOS 仍走「设置」下拉。两端都监听 `keydown`，`⌘,` / `Ctrl+,` 打开面板；`SettingsDialog.open()` 在已打开时直接返回，托盘事件与快捷键叠加不会重复 `showModal`。

`MonitorApp.vue`：`open-capture` 的 `title` 用当前快捷键文案。

`capture-controller.ts`：头部提示改为「⌘⇧X 快速区域截图」/「全局快捷键已关闭」/「快捷键不可用」三种；延时分区的复选框文案与状态文案使用配置秒数，勾选初值取 `delay.enabled`。

托盘菜单：`status::build_menu(app, seconds)` 统一构造菜单，`status::refresh_capture_menu(app, seconds)` 在设置变化后 `tray.set_menu` 重建，标题变为「延时截图 · N 秒」，并加入「截图设置…」。

跨窗口同步：设置保存在 Rust，保存成功后在 `localStorage` 写入一个 `disklens.capture-settings-rev` 时间戳；主窗口、菜单栏弹窗和截图工作台监听 `storage` 事件与窗口 `focus`，收到后重新读取设置刷新文案，不把设置本体放进 `localStorage`。

## 4. 交互

```text
主窗口                                   设置面板
┌──────────────────────────────┐         ┌──────────────────────────┐
│ 桌面脉搏  磁盘分析 应用清理 … │         │ 设置                     │
│                    选择文件夹… │         │ 全局快捷键   ⌘⇧X  [更改] │
└──────────────────────────────┘         │             [恢复默认]   │
                                           │             启用 [开]    │
托盘图标右键菜单                           │ 延时截图  启用 [关]  3 秒│
  打开 桌面脉搏                            │ 入口 …                   │
  更新…                                    │                    [完成]│
  主题…                                    └──────────────────────────┘
  截图工作台                                         ▲
  区域截图                                           │
  延时截图 · 3 秒                                    │
  截图设置…  ────────────────────────────────────────┘
  退出
```

录制态：面板内出现「请按下新的组合键…」，按 Esc 或「取消」退出；只按修饰键不结束录制。

## 5. 边界与异常

| 场景 | 处理 |
| --- | --- |
| 组合被系统或其他应用占用 | 注册失败，回滚上一次可用组合，面板提示可换一个 |
| 只有修饰键 / 不支持的键 | 录入阶段拒绝，提示「请再按一个字母、数字或功能键」 |
| 快捷键关闭 | 原生注销；入口文案显示「已关闭」，其余入口不受影响 |
| 配置文件损坏 | 读取失败回落默认值，下次保存时覆盖 |
| 浏览器预览没有 Tauri | `ui/shared/tauri.ts` 的 `invoke` / `listen` 在缺少 `__TAURI__` 时返回失败的 Promise，面板回落到默认值并在状态行提示，`onMounted` 里的其他监听不会被同步异常中断 |
| 面板已打开时再触发入口 | 快捷键或托盘事件只复用现有面板，不会重复 `showModal` |
| Windows | 快捷键、延时与截图入口都可用：快捷键走 `RegisterHotKey`，抓屏走 GDI；窗口截图、系统框选与 OCR 仍仅 macOS，工作台按 `capture_features` 隐藏这些按钮 |
| 多窗口文案不同步 | 设置本体存在 Rust；保存后通过 `disklens.capture-settings-rev` 触发各窗口重新读取，主窗口、菜单栏弹窗与截图工作台在挂载、窗口获焦时也会刷新 |
| 延时值越界 | 后端夹到 1–10，前端输入同样限制 |

## 6. 验证

已在 Windows 开发环境完成：

1. `npm run typecheck` 通过。
2. `npm run ui:build` 通过，`ui-dist` 正常生成五个入口。
3. `cargo fmt --check` 通过，`cargo check` 通过（无警告）。
4. 浏览器预览设置面板：分区排版、录制态（`请按下新的组合键…`、按钮切换为「取消」）、空按键提示均符合预期。
5. 浏览器预览下右上角「设置」按钮与 `Ctrl+,` 都能打开面板，已打开时重复触发不报错，录制态优先吞掉按键。
6. Windows 单元测试：GDI 抓屏尺寸等于 `capture_display_size`、固定区域裁剪、PNG 往返、热键注册与注销、默认组合映射。

待 macOS 真机确认：

1. 改快捷键后立即生效，重启后保留；关闭快捷键后原组合不再触发，其他入口仍可用。
2. 组合被占用时回滚到上一次可用组合并提示。
3. 延时改为 5 秒后，工作台复选框与托盘菜单文案一致，实际等待 5 秒。
4. 托盘「截图设置…」能拉起主窗口并打开面板，`⌘,` 也能打开且不与录制态抢按键。

## 7. 实施清单

- [x] 调研现有实现与入口
- [x] `src-tauri/src/settings.rs`：模型、持久化、命令
- [x] `src-tauri/native/capture.m`：动态注册/注销快捷键
- [x] `src-tauri/src/capture/mod.rs`：键码映射、可配置延时、`setup` 接收设置
- [x] `src-tauri/src/status/mod.rs`：菜单构造与刷新、「截图设置…」项
- [x] `src-tauri/src/main.rs`：注册状态与命令、启动顺序（设置先于托盘菜单）
- [x] `ui/shared/capture-settings.ts`、`ui/workspace/SettingsDialog.vue`
- [x] 主窗口、菜单栏弹窗、截图工作台文案联动
- [x] Windows 主窗口「设置」按钮与 `⌘,` / `Ctrl+,` 键盘入口
- [x] 托盘右键菜单提供截图设置，macOS 主窗口的「设置」下拉也能打开同一面板
- [x] AGENT.md 源码入口与验证章节补充
- [ ] macOS 真机验证快捷键注册、延时等待与托盘菜单

内容由AI生成

---
AIGC:
  Label: "1"
  ContentProducer: 001191340100MA8QP9WJ5400000
  ProduceID: 8aaa88e3-2a2f-46f6-abd7-06213da77c61:31117975-d997-4afc-beb1-65e50768b70d
  ReservedCode1: ""
  ContentPropagator: 001191340100MA8QP9WJ5400000
  PropagateID: 8aaa88e3-2a2f-46f6-abd7-06213da77c61:31117975-d997-4afc-beb1-65e50768b70d
  ReservedCode2: ""
---
