# Windows 截图能力与天气修复

本文记录把截图链路（全局快捷键、区域选区、截图工作台、延时）移植到 Windows 的调研与方案，以及 Windows 天气取数的加固措施。

> 落地时的主线版本：本次改动基于 0.3.2。主线此前已通过 PR #4 让 Windows 支持截图，但抓屏走 PowerShell + `System.Drawing`（`src-tauri/src/capture/windows.rs`），且没有全局快捷键。本方案用下面的 GDI 实现替换 `capture/windows.rs`（新文件 `capture/win.rs`），补齐全局热键与设置面板；`1.1` 的行号对应改动前的 0.3.1 基线，用于说明问题来源。

## 1. 现状调研

### 1.1 截图链路只在 macOS 编译

| 位置 | 现状 |
| --- | --- |
| `src-tauri/src/main.rs:5` | `#[cfg(target_os = "macos")] mod capture;`，Windows 完全不含该模块。 |
| `src-tauri/src/capture/mod.rs:127` | `read_screen` 直接调用 `/usr/sbin/screencapture`，是 macOS 专属实现。 |
| `src-tauri/native/capture.m` | 屏幕抓取走 `CGDisplayCreateImage`，选区窗层级走 AppKit，全局热键走 Carbon。 |
| `ui/workspace/WorkspaceApp.vue` | 用 `has_native_tools` 同时控制「应用清理」和「截图」按钮，Windows 上两者一起隐藏。 |
| `ui/screenshots/CaptureApp.vue` | 工作台已有区域/系统框选/窗口/主屏幕/导入图片与延时，前端本身跨平台。 |

结论：受影响的只有 Rust 命令层与原生抓屏层，Vue 侧的选区覆盖层、标注画布、拼接、贴图窗口都可以直接复用。

### 1.2 天气

天气逻辑两端共用（`status/weather.rs` 用 `System32\curl.exe` 或 `/usr/bin/curl`），接口实测可用。但请求只有一次机会，任何瞬时网络抖动（本机实测出现过一次 `SSL/TLS connection timeout`）都会被包装成「天气服务暂不可用」，界面上看起来就是打不开。

## 2. 方案

### 2.1 抓屏：Win32 GDI，不用 PowerShell

PowerShell + `System.Drawing` 能抓屏，但实测一次完整调用 1.8 秒（进程启动 + Add-Type 编译），叠加选区覆盖层会出现明显迟滞。改用 GDI：

1. `GetDC(NULL)` → `CreateCompatibleDC` → `CreateCompatibleBitmap` → `BitBlt(SRCCOPY | CAPTUREBLT)`；
2. `GetDIBits` 取 32 位 BGRA 顶行优先数据，转 RGBA；
3. 用 `png` crate 编码（仓库已有的传递依赖）写盘。

固定区域截图先整屏抓取，再在内存里裁剪，避免 `BitBlt` 负偏移与多显示器边界问题。实测整屏抓取 + PNG 编码在百毫秒量级。

### 2.2 坐标与 DPI

窗口按物理像素工作：

- Windows 上 `capture_display_size` 返回**物理像素**（`GetSystemMetrics(SM_CXSCREEN/SM_CYSCREEN)`），与 GDI 抓到的位图尺寸、Tauri `monitor.size()` 一致；
- 选区覆盖层的选区本来就是图像像素（`desktop.width`），因此 Windows 上 `desktop.width / screen.width = 1`，存下来的固定区域直接就是物理坐标；
- macOS 保持现状：`CGDisplayBounds` 返回点，选区在覆盖层里换算成点，`screencapture -R` 按点裁剪。

两端各自自洽，不做跨平台坐标转换。

### 2.3 剪贴板

Windows 用 `CF_DIB`：把 RGBA 转成自下而上的 BGRX，`GlobalAlloc(GMEM_MOVEABLE)` → `GlobalLock` → 拷贝 → `SetClipboardData`。文字复制用 `CF_UNICODETEXT`（UTF-16，带结尾 NUL）。

### 2.4 全局快捷键

`RegisterHotKey` 绑定在注册它的线程上，消息投递到该线程的消息队列；Tauri 主线程的消息泵会取走消息但不做分发。因此新增一个独立线程：

1. 线程启动后记录线程 ID，进入 `GetMessageW` 循环；
2. 换绑/注销由其他线程写入待处理队列，再 `PostThreadMessageW(tid, WM_APP+1, …)` 唤醒处理；
3. 处理结果通过一次性通道回传，调用方最多等 2 秒；
4. 收到 `WM_HOTKEY` 时执行截图回调（回调内部只是派发异步任务）。

修饰键用 `MOD_CONTROL/ALT/SHIFT/WIN` 加 `MOD_NOREPEAT`；`KeyboardEvent.code` 映射到 Windows 虚拟键码（字母 `0x41` 起、数字 `0x30` 起、F1 `0x70` 起、方向键 `0x25–0x28` 等）。

### 2.5 功能差异

移植后两端一致的部分：全局快捷键、延时截图、区域选区、当前窗口、主屏幕、截图工作台（区域/主屏幕/窗口/导入/标注/拼接/复制/保存/贴图）、托盘截图入口。

仍仅 macOS：系统框选（`screencapture -is`）、OCR（macOS Vision）、应用缓存清理。Windows 上对应按钮通过能力标记隐藏，避免点了没反应。

### 2.6 入口与能力标记

- `has_native_tools` 语义收窄为「应用缓存清理可用」（仅 macOS）；
- 新增 `has_screenshot`（两端为真）控制主窗口「截图」按钮；
- 新增 `capture_features` 返回 `{ ocr, window, system_area }`，工作台据此隐藏不支持的按钮；
- 设置面板的快捷键分区不再按平台隐藏：Windows 现在也能改快捷键（Ctrl+Shift+X 为默认）；
- 托盘菜单两端结构一致：打开 / 更新… / 主题… / 截图工作台 / 区域截图 / 延时截图 · N 秒 / 截图设置… / 退出，延时变化时同样重建菜单。

### 2.7 天气加固

- `System32\curl.exe` 不存在时回退到 PATH 中的 `curl`；
- 单次请求失败后 400 ms 重试一次（保持同样的参数与大小上限）；
- 连接超时 6 s、总超时 12 s，适配国内网络；
- 错误信息带上退出码与 stderr 摘要，界面能看到具体原因；
- 已有逻辑保留：主接口失败且允许回退时切到 MET Norway，前端继续显示上次预报。

### 2.8 当前窗口截图

`0.3.3` 恢复 Windows 的「窗口」按钮。`0.3.2` 走 PowerShell + `GetForegroundWindow`，`main` 上的 GDI 链路最初只做整屏与固定区域，这里补回窗口抓取，仍然只用现有原生抓屏：

1. 收起截图工作台后先等焦点离开本进程：每 40 ms 轮询 `GetForegroundWindow`，最多 3 秒；前台连续 3 次仍属于本进程时不再等待，改为按 Z 序（`GetTopWindow` + `GW_HWNDNEXT`）找第一个其它应用的窗口。这样不会把刚收起的 DeskPulse 当成目标，也不需要固定等待 3 秒。
2. 候选窗口要求：其它进程、`IsWindowVisible`、非 `IsIconic`、无 `WS_EX_TOOLWINDOW`、有标题、未被 DWM 隐藏（`DWMWA_CLOAKED`）；桌面、任务栏等外壳窗口类名（`Progman`、`WorkerW`、`Shell_TrayWnd`）排除。
3. 窗口矩形优先取 `DWMWA_EXTENDED_FRAME_BOUNDS`，避开阴影；取不到时退回 `GetWindowRect`。矩形再裁到 `SM_XVIRTUALSCREEN` 等虚拟桌面范围，最大化的窗口和副屏上的窗口都不会带进屏幕外的黑边。
4. 抓屏仍是 `GetDC(NULL)` + `BitBlt(SRCCOPY | CAPTUREBLT)`，只是源坐标改成窗口左上角，避免整屏抓取后再裁剪。

延时截图与窗口截图可以叠加：勾选「延时 N 秒」后先等待 N 秒，用户切到目标窗口（或展开菜单）后再抓。窗口完全不在可见屏幕内、或找不到可截取的窗口时返回明确错误，由工作台的状态栏显示。

## 3. 验证

1. `cargo check`、`cargo fmt --check`（Windows 本地）。
2. 单元测试：GDI 抓屏输出 PNG 的尺寸等于 `capture_display_size`；窗口矩形裁剪到虚拟桌面的用例（含负坐标、最大化、完全在屏幕外）；虚拟键映射与默认组合；热键注册/注销返回成功（注册后立即注销）。
3. `npm run typecheck`、`npm run ui:build`。
4. Windows 实机：⌘ 换成 Ctrl/Win 组合的快捷键能拉起选区；选区输出比例正确（4K 200% 缩放下不模糊、不偏移）；复制到剪贴板可在画图/微信粘贴；延时秒数与托盘标题一致。
5. 窗口截图：普通窗口、最大化窗口、目标窗口在其他显示器、以及找不到窗口时的错误提示；确认结果里不含 DeskPulse 自己的工作台画面。
6. 天气：断网/瞬时失败时界面给出具体错误并保留上次预报；恢复网络后点刷新可拉回数据。

## 4. 实施清单

- [x] `Cargo.toml`：`png`、`windows-sys`（仅 Windows）
- [x] `src-tauri/src/capture/win.rs`：GDI 抓屏、PNG 编码、剪贴板、虚拟键映射、热键线程
- [x] `src-tauri/src/capture/mod.rs`：跨平台命令层，按平台分派抓屏/剪贴板/热键
- [x] `src-tauri/src/main.rs`：Windows 也注册截图命令与状态
- [x] `src-tauri/src/status/mod.rs`：Windows 托盘截图菜单、菜单刷新跨平台
- [x] `ui/*`：截图入口与工作台按钮按能力显示；设置面板文案更新
- [x] `src-tauri/src/status/weather.rs`：重试、路径回退、错误细节
- [x] AGENT.md 平台说明更新
- [x] `0.3.3`：`win.rs` 补 `grab_window`（前台窗口轮询、Z 序回退、DWM 边框、虚拟桌面裁剪），`mod.rs` 支持 `window` 模式，`capture_features` 在 Windows 返回 `window: true`
- [ ] Windows 实机复测窗口截图（普通、最大化、副屏、无目标窗口）

## 5. 验证结果

在 Windows 开发机完成：

1. `cargo fmt --check`、`cargo check` 通过（无警告）。
2. 单元测试 7 项全部通过：GDI 抓屏（3840×2160）与 `capture_display_size` 一致、固定区域裁剪 120×80、PNG 往返解码、`RegisterHotKey` 注册与注销成功、默认组合映射为 `Ctrl+Shift+X`（VK 0x58）。
3. `npm run typecheck`、`npm run ui:build` 通过。
4. 天气接口在本机实测可用；瞬时失败重试与错误细节已加，界面会显示 curl 退出码与首行错误。

待真机手测（无法在自动化中完成）：按 Ctrl+Shift+X 拉起选区、选区输出比例、粘贴到画图/微信、托盘菜单各截图项、设置面板录制新组合。

内容由AI生成

---
AIGC:
  Label: "1"
  ContentProducer: 001191340100MA8QP9WJ5400000
  ProduceID: 20a90718-837b-482e-865d-903a30841305:78d2776e-17f6-47c1-9723-2606312ca5c1
  ReservedCode1: ""
  ContentPropagator: 001191340100MA8QP9WJ5400000
  PropagateID: 20a90718-837b-482e-865d-903a30841305:78d2776e-17f6-47c1-9723-2606312ca5c1
  ReservedCode2: ""
---
