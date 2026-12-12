---
AIGC:
  Label: "1"
  ContentProducer: 001191340100MA8QP9WJ5400000
  ProduceID: 234b3962-cf9f-442a-bb93-375c5812366d:a326c8f5-d479-4ffe-a323-f3b286088bb4
  ReservedCode1: ""
  ContentPropagator: 001191340100MA8QP9WJ5400000
  PropagateID: 234b3962-cf9f-442a-bb93-375c5812366d:a326c8f5-d479-4ffe-a323-f3b286088bb4
  ReservedCode2: ""
---
# 功能拓展与优化清单

本文是一次全量调研的结果：按「现状依据（文件位置）→ 缺口 → 建议做法」整理可拓展、可优化的点，供排期时取舍。工作量按一个人估算，`小` ≤ 0.5 天，`中` 1–3 天，`大` ≥ 1 周。

## 1. 结论速览

> 第一批 Q1–Q5、T1 已实现，设计与验证记录见 [运行时与输出偏好](APP-LIFECYCLE.md)。

| 编号 | 事项 | 影响 | 工作量 | 优先级 |
| --- | --- | --- | --- | --- |
| Q1 | 单实例运行 ✅ 已实现 | 高 | 小 | P0 |
| Q2 | 开机自启 ✅ 已实现 | 中 | 小 | P0 |
| Q3 | Windows 电池卡片 ✅ 已实现 | 高 | 小 | P0 |
| Q4 | 保存偏好（默认目录、命名、自动复制） ✅ 已实现 | 高 | 小 | P0 |
| Q5 | 日志与诊断导出 ✅ 已实现 | 中 | 小 | P0 |
| Q6 | 设置面板扩成「通用 / 截图 / 状态 / 关于」 | 高 | 中 | P0 |
| Q7 | 设置面板快捷键（当前只能从托盘右键进入） | 中 | 小 | P0 |
| F1 | 多显示器截图 | 高 | 中 | P1 |
| F2 | Windows 窗口截图 | 高 | 中 | P1 |
| F3 | Windows OCR | 中 | 中 | P1 |
| F4 | Windows 应用清理 | 高 | 大 | P1 |
| F5 | 截图历史 / 最近截图 | 中 | 中 | P1 |
| F6 | 贴图增强（缩放、透明度、点击穿透） | 中 | 中 | P1 |
| C1 | Windows GPU 与风扇转速 | 中 | 大 | P2 |
| C2 | 状态阈值提醒 | 中 | 中 | P2 |
| C3 | 进程操作（结束、定位、忽略） | 中 | 中 | P2 |
| C4 | 指标历史曲线 | 中 | 中 | P2 |
| D1 | 重复文件查找 | 中 | 中 | P2 |
| D2 | 大文件按时间/类型筛选、导出 CSV | 中 | 小 | P2 |
| E1 | 互传文本与剪贴板 | 中 | 中 | P2 |
| E2 | 互传 HTTPS 与配对码 | 中 | 中 | P3 |
| E3 | 互传自动发现（mDNS） | 中 | 大 | P3 |
| A1 | 自动滚动长截图 | 高 | 大 | P3 |
| A2 | 截图美化（圆角阴影、背景、水印） | 低 | 中 | P3 |
| T1 | CI 加 fmt / clippy / test ✅ 已实现 | 中 | 小 | P0 |
| T2 | 前端单元测试（拼接、标注、选区） | 中 | 中 | P2 |
| T3 | 中英文国际化 | 低 | 大 | P3 |
| R1 | Windows 签名、macOS 公证 | 高 | 中 | P1（运维） |

## 2. P0：半日级改动，收益直接

### Q1 单实例运行

- 现状：`src-tauri/Cargo.toml:18-25` 只启用了 dialog、updater、process 三个插件，没有单实例保护。重复双击会起第二个进程，托盘出现两个图标、`capture-settings.json` 与 `cleanup-history.json` 两个进程同时读写。
- 建议：接入 `tauri-plugin-single-instance`，第二次启动时把已有进程的主窗口拉到前台（和 `status::open_main` 复用同一段逻辑）。

### Q2 开机自启

- 现状：全仓库没有 `loginItem` / `LaunchAgent` / 注册表 Run 项相关代码，托盘常驻类应用通常会提供这个开关。
- 建议：桌面端加 `tauri-plugin-autostart`，开关放进 Q6 的「通用」分区，默认关闭。

### Q3 Windows 电池卡片

- 现状：`src-tauri/src/status/mod.rs:188-191` 的 `battery()` 在 Windows 直接 `return None`，所以状态页永远显示「未读取到内置电池」（实机截图已复现）。
- 建议：改用 `GetSystemPowerStatus`（`windows_sys::Win32::System::Power`，本地 crate 已包含）读 `ACLineStatus` 与 `BatteryLifePercent`，映射到现有 `Battery { percent, source, charging }`，前端不用改。

### Q4 保存偏好

- 现状：`src-tauri/src/capture/mod.rs:834-860` 的 `save_capture` 每次都弹系统对话框，文件名固定 `DeskPulse.png`，不记目录；截完既不自动保存也不自动复制。
- 建议：`capture-settings.json` 增加 `save: { directory, nameTemplate, autoCopy, autoSave }`。默认目录留空时仍弹对话框；填了就直接写入 `目录/DeskPulse-20261212-164500.png`，并在托盘发一条「已保存」提示。自动复制走现有 `copy_capture`。

### Q5 日志与诊断导出

- 现状：没有任何日志插件，排障只能靠用户复述；`capture/win.rs` 里也有失败即返回的路径，出问题时现场信息丢了。
- 建议：接入 `tauri-plugin-log` 写到 `app_log_dir()`，保留 7 天，设置面板「关于」里加「导出诊断包」（日志 + 设置 JSON + 版本信息）。

### Q6 设置面板长出「通用」分区

- 现状：`ui/workspace/SettingsDialog.vue` 只有「截图快捷键 / 延时截图 / 截图入口」三个分区；主题是独立对话框；自启、保存位置、状态刷新间隔、互传默认目录都没有落点。
- 建议：改成带左侧分栏的「通用 / 截图 / 状态 / 互传 / 关于」，主题面板并入「通用」，`settings.rs` 从 `CaptureSettings` 扩成 `Settings`（旧文件做字段级兼容读取，缺失字段取默认值）。

### Q7 设置面板的键盘入口

- 现状：入口只剩托盘右键菜单（`docs/TRAY-MENU.md`），没有快捷键，键盘用户和非鼠标场景进不去。
- 建议：在 `settings.json` 里再加一个 `open_settings` 快捷键（默认不占用，让用户自己录），复用 Q6 的记录控件和冲突回滚逻辑。

### T1 CI 补跑检查

- 现状：`.github/workflows/desktop-build.yml:51-52` 只在打 tag / 手动触发时跑 `npm run typecheck`，没有 `cargo fmt --check`、`cargo clippy`、`cargo test`。
- 建议：新增 `checks.yml`，PR 与 push 到 main 时跑 fmt + clippy + typecheck；`cargo test` 里的抓屏与热键用例在无桌面环境会失败，用 `#[cfg_attr(not(has_desktop), ignore)]` 或 `--skip windows_capture` 拆开。

## 3. P1：肉眼可见的能力缺口

### F1 多显示器截图

- 现状：`src-tauri/src/capture/mod.rs:390` 的选区覆盖层只取 `primary_monitor()`，副屏完全无法框选；双屏用户要么挪窗口，要么放弃。
- 建议：按 `available_monitors()` 的虚拟桌面范围建窗（或在每块屏各建一个 overlay 并由主窗口统一编排），选区坐标带上显示器标识换算。两端共用一套前端逻辑，只在 Rust 侧做坐标映射。

### F2 Windows 窗口截图

- 现状：`src-tauri/src/main.rs:1214-1222` 的 `capture_features` 中 `window: cfg!(target_os = "macos")`，Windows 工作台没有「窗口」方式。
- 建议：`EnumWindows` 列出可见顶层窗口 → 悬停高亮 → 选中后 `GetWindowRect` 裁剪已抓的整屏位图（不必用 `PrintWindow`，避免黑屏与 DWM 合成问题）。选窗交互可以复用 overlay 工程。

### F3 Windows OCR

- 现状：`capture/mod.rs:756` 直接返回「Windows 版暂不支持文字识别」，工作台与选区都隐藏「识别」按钮。
- 建议：走 WinRT `Windows.Media.Ocr`（系统自带、支持中英文、离线），`windows` crate 已在依赖树里，加一个 `ocr.rs` 即可；失败时退回「未安装语言包」提示。

### F4 Windows 应用清理

- 现状：`main.rs:1198` 的 `has_native_tools()` 只在 macOS 为真，`WorkspaceApp.vue:769` 据此隐藏「应用清理」整页；`scan/cache_rules.rs` 的 9 组规则全部指向 `~/Library/Caches` 这类 macOS 路径。
- 建议：抽一层「缓存根目录」抽象（macOS 走 Library，Windows 走 `%LOCALAPPDATA%` / `%APPDATA%` / `%TEMP%`），规则表加平台字段；清理仍走现有「移动到回收站 + 身份校验」流程。工作量最大但价值最高 —— 这是 Windows 用户目前完全用不到的主功能。

### F5 截图历史

- 现状：`src-tauri/src/store.rs` 只持久化清理历史（50 条）与自定义目录，截图产物不落地，一旦关掉工作台就找不回来。
- 建议：每次输出（保存 / 复制 / 贴图）都写一份缩略图到 `app_data_dir()/shots/`，保留最近 50 张；托盘菜单加「最近截图」，主窗口加一个横向缩略图条，支持「重新贴图 / 复制 / 在文件夹中显示 / 删除」。

### F6 贴图增强

- 现状：`capture/mod.rs:880-890` 建贴图窗口时只设了 `always_on_top` 与尺寸上限，`ui/screenshots/PinApp.vue` 只渲染一张静态图，没有缩放、透明度、点击穿透，也没有关闭入口（只能靠系统标题栏的关闭按钮或右键）。
- 建议：滚轮缩放、`Ctrl+滚轮` 透明度、双击切「点击穿透」（`set_ignore_cursor_events`）、`Esc` 关闭、缩略图角标显示原始尺寸。多张贴图可按 `pin-N` 标签统一管理（现在已经有 `state.pins` 容器）。

### R1 签名与公证

- 现状：`README.md` 明确写「项目未配置 Developer ID 和 Apple 公证」；Windows 安装包也未签名。
- 建议：macOS 公证 + Windows 代码签名证书。代码不用改，属于发布链路，但直接影响用户「敢不敢装」，优先级按受众决定。

## 4. P2：体验增强

### C1 Windows GPU 与风扇

- 现状：`status/mod.rs` 的 `#[cfg(windows)] fn sensors()` 全部填 `-1`，于是 GPU 显示「GPU 数据未开放」、散热显示「未读取到转速」。
- 建议：GPU 用 PDH 计数器（`\GPU Engine(*)\Utilization Percentage` 汇总）；温度与转速需要 WMI / 厂商 SDK，可先只上占用率，温度留空并在 UI 标注「未开放」，避免长期显示 `-1`。

### C2 阈值提醒

- 现状：`ui/shared/useStatus.ts:38` 每 2 秒采样，数据只用于展示，没有判定。
- 建议：内存 > 85%、启动卷 > 90%、温度 > 阈值时发一条系统通知（同值 30 分钟内不重复），阈值在设置「状态」分区可调。

### C3 进程操作

- 现状：状态页的进程表只读（`DashboardPage.vue` 渲染 `name/memory/cpu/pid`）。
- 建议：右键「结束进程 / 在访达中显示 / 复制 PID / 忽略此应用」；结束进程走 `sysinfo` 的 kill，需要二次确认。

### C4 历史曲线

- 现状：卡片里只有即时数值与 6 格小条纹，没有趋势。
- 建议：内存里保留最近 5 分钟采样，卡片内画 sparkline，hover 显示峰值与均值。纯前端，不动 Rust。

### D1 重复文件查找

- 现状：磁盘分析只有面积图、大文件、类型占比（`scan/mod.rs:1265` `large_files`、`:1283` `type_shares`）。
- 建议：先按大小分组，再按前 4KB 哈希，最后全量哈希；结果页给出「保留最早/最短路径」的批量选择。注意与现有扫描取消、进度事件复用。

### D2 大文件筛选与导出

- 现状：大文件列表没有时间维度，也不能导出。
- 建议：加「最近 30 天未访问」「仅视频/图片/压缩包」筛选，「导出 CSV」，复用现有 `plan_large_files`。

### E1 互传文本与剪贴板

- 现状：`device_hub` 目前只处理文件（`hub_offer_files`、`hub_open_share`），网页端只能传文件。
- 建议：加一个 `text` 通道，网页粘贴文本 → 桌面一键复制；桌面「发送剪贴板」按钮 → 网页展示。注意长度上限与敏感内容提示。

### T2 前端单元测试

- 现状：测试全在 Rust（`cargo test`），`stitch.ts`（滚动拼接重叠计算）、`annotation.ts`、`selection.ts` 这些纯函数没有任何覆盖。
- 建议：引入 vitest，先把这三个模块的边界（零重叠、单行重叠、坐标越界）测起来，这些正是用户最容易撞到的问题。

## 5. P3：大工程，先立项再动

### A1 自动滚动长截图

现状：滚动拼接靠人工——先定范围，再「三秒内滚动一点并停下」（`capture-controller.ts` 的状态文案就是这么写的），重叠像素还要手工兜底。建议：捕获后在范围内循环发滚轮事件（macOS `CGEvent`，Windows `SendInput`）、逐帧比对到画面不再变化即停，最后自动拼接。风险在于各应用滚动行为差异大（Electron、终端、PDF），需要明确的失败退路。

### E2 / E3 互传传输层

- HTTPS + 配对码：现在是「可信局域网内同意使用未加密 HTTP」（`TransferPage.vue` 的勾选项），公共 Wi-Fi 下等于明文。
- mDNS 自动发现：现在必须手动选网卡地址、由对方扫二维码进网页。

### A2 截图美化

圆角、阴影、渐变背景、水印、设备边框 —— 面向「发到社交平台」的场景，属于锦上添花，和工具定位略有偏离，看受众再定。

### T3 国际化

目前所有文案硬编码中文。真要做，得先抽 `ui/shared/i18n.ts` 并把 Rust 侧的托盘菜单、错误信息一起纳入（错误信息现在是中文 `String`，需要改成错误码 + 前端翻译）。

## 6. 不建议做

| 想法 | 理由 |
| --- | --- |
| 云端图床 / 自动上传分享 | 引入账号体系、上传流量与合规成本，与「本地优先」定位冲突。 |
| 截图协作标注、评论 | 需要服务端，现有互传只解决同一局域网的点对点。 |
| 全量美化模板商店 | 维护成本高、更新频繁，收益集中在少数分享场景。 |
| 用 PowerShell 影像抓屏做兼容回退 | 实测单次约 1.8 秒，体验倒退；现有 GDI 方案已覆盖。 |

## 7. 推进建议

按既有约定，每项落地前先出一份 `docs/` 设计文档（现状依据、数据模型、两端差异、边界异常、验证步骤），再动手。

建议的批次：

1. **第一批（一周内可交付）**：Q1、Q2、Q3、Q4、Q5、T1 —— 都是小改动，但直接影响「装了就一直在用」的体验，且不碰截图核心链路，回归风险低。
2. **第二批**：Q6 + Q7 + F1 + F5 —— 把设置面板撑起来，同时解决双屏截图与「截完找不回」两个高频抱怨。
3. **第三批**：F2 + F3 + F6 —— 补齐 Windows 截图方式与贴图手感。
4. **独立立项**：F4（Windows 应用清理）、A1（自动滚动长截图）、R1（签名公证）—— 都需要单独评估，不宜塞进迭代。