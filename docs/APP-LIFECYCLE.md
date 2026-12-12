---
AIGC:
  Label: "1"
  ContentProducer: 001191340100MA8QP9WJ5400000
  ProduceID: 14ec1ce8-4e69-43f2-9ce4-af2ebf6c7c19:1c1239e1-be5c-4666-9e82-4d7c14815c95
  ReservedCode1: ""
  ContentPropagator: 001191340100MA8QP9WJ5400000
  PropagateID: 14ec1ce8-4e69-43f2-9ce4-af2ebf6c7c19:1c1239e1-be5c-4666-9e82-4d7c14815c95
  ReservedCode2: ""
---
# 单实例、开机自启、日志与输出偏好

本文是 [功能拓展与优化清单](FEATURE-BACKLOG.md) 第一批（Q1–Q5、T1）的设计文档：单实例运行、开机自启、Windows 电池卡片、截图输出偏好、日志与诊断导出，以及 CI 检查。两端（macOS / Windows）行为一致。

## 1. 现状依据

| 事项 | 现状 |
| --- | --- |
| 单实例 | `src-tauri/Cargo.toml` 只启用 dialog、updater、process；重复启动会起第二个进程，托盘出现两个图标，`capture-settings.json` 与 `cleanup-history.json` 被两个进程交替读写。 |
| 开机自启 | 全仓库没有登录项相关代码，托盘常驻应用缺少最基本的常驻开关。 |
| Windows 电池 | `src-tauri/src/status/mod.rs:188-191` 的 `battery()` 在 Windows 直接 `return None`，状态页固定显示「未读取到内置电池」。 |
| 保存行为 | `src-tauri/src/capture/mod.rs` 的 `save_capture` 每次弹对话框，文件名固定 `DeskPulse.png`，不记上次目录，保存后不复制。 |
| 日志 | 没有日志文件，出问题只能靠用户口述；`save_capture`、热键注册等失败路径的现场信息没有落盘。 |
| CI | `.github/workflows/desktop-build.yml` 只在打 tag / 手动触发时跑，且只执行 `npm run typecheck`，没有 fmt / clippy / test。 |

## 2. 单实例

- 接入 `tauri-plugin-single-instance`，**注册为第一个插件**（Tauri 要求）。
- 第二次启动时插件回调里调用现有 `status::open_main`，把主窗口显示并聚焦，然后第二个进程退出。
- 不改任何窗口逻辑，重复启动的体验与「点托盘打开」一致。

## 3. 开机自启

- 接入 `tauri-plugin-autostart`，macOS 用 `MacosLauncher::LaunchAgent`，Windows 写注册表 Run 项。
- 开关状态**以系统为准**：命令 `autostart_enabled` 现场查询，不在 JSON 里另存一份，避免两边不一致。
- 命令 `set_autostart(enabled)` 直接启停；失败时把原生错误回传给面板。

## 4. Windows 电池卡片

- 用 `GetSystemPowerStatus`（`windows_sys::Win32::System::Power`）读取，映射到现有 `Battery { percent, source, charging }`，前端零改动。
- 字段映射：`ACLineStatus == 1` → 电源适配器；`BatteryFlag & 8` → 正在充电；`BatteryFlag == 128` 或 `BatteryLifePercent > 100` → 无电池，返回 `None`（保持「未读取到内置电池」文案）。
- `Cargo.toml` 的 windows-sys features 增加 `Win32_System_Power`。

## 5. 输出偏好

`capture-settings.json` 增加一段，旧文件缺字段时取默认值，不影响已有机型：

```json
{
  "shortcut": { "...": "不变" },
  "delay": { "...": "不变" },
  "output": {
    "directory": "",
    "template": "DeskPulse-{date}-{time}",
    "auto_copy": false,
    "auto_save": false
  }
}
```

- `directory` 为空时仍每次弹对话框，非空时对话框定位到该目录。
- `auto_save` 且目录非空 → 直接写入，不弹对话框。
- `template` 支持 `{date}`（YYYYMMDD）与 `{time}`（HHMMSS），由前端用本地时间渲染后连文件名一起传给 Rust，Rust 只做非法字符清洗，避免引入时区依赖。
- `auto_copy` → 保存成功后把 PNG 复制到剪贴板，复用现有 `copy_capture` 的两端实现。
- 命令 `save_capture_output` 保存该段；`pick_save_directory` 复用 dialog 插件选目录，前端不新增 JS 依赖。

## 6. 日志与诊断

- 接入 `tauri-plugin-log`：同时输出到 stdout 与 `app_log_dir()/DeskPulse.log`，按文件轮转保留 7 份。
- 记录点：启动、设置变更、快捷键注册成功/失败、截图保存路径与失败原因。
- 「关于」分区提供两个动作：
  - `open_log_folder`：在访达 / 资源管理器中打开日志目录；
  - `export_diagnostics`：把版本、平台、当前设置 JSON、日志尾部 200 行写成一个 `DeskPulse-诊断.txt`，经对话框另存。

## 7. CI 检查

新增 `.github/workflows/checks.yml`，在 PR 与 push 到 main 时运行：

| job | 平台 | 内容 |
| --- | --- | --- |
| frontend | ubuntu | `npm ci` + `npm run typecheck` |
| rust-fmt | ubuntu | `cargo fmt --check`（只装组件，不编译） |
| rust-check | macos-15 | `cargo clippy -- -D warnings` + `cargo test` |
| rust-windows | windows-2025 | `cargo clippy -- -D warnings` + `cargo test -- --skip windows_` |

Windows 的抓屏与热键用例需要可交互桌面会话，CI 里按名字跳过；本地仍默认执行，保持现有验证强度。

## 8. 边界与异常

| 场景 | 处理 |
| --- | --- |
| 第二个进程在第一个尚未创建窗口时启动 | 回调里 `open_main` 失败即静默退出，不阻塞启动。 |
| 自启被系统策略禁用 | 命令返回错误原文，面板显示并保持开关为实际状态。 |
| 保存目录被删除或无写权限 | 回退到弹对话框，并提示目录不可用。 |
| 模板被清空 | 使用默认模板 `DeskPulse-{date}-{time}`。 |
| 同一秒内重复保存 | 文件名追加 `-2`、`-3`，不覆盖已有文件。 |
| 日志目录不可写 | 只保留 stdout 输出，不阻塞应用启动。 |

## 9. 验证

1. `cargo fmt --check`、`cargo clippy -- -D warnings`、`cargo test`（Windows 需桌面会话）。
2. `npm run typecheck`、`npm run ui:build`。
3. 实机：重复启动只有一个托盘图标；开关自启后注册表 / LaunchAgent 出现对应项；Windows 状态页电池卡片有数值；保存目录与模板生效、同名文件不覆盖；日志文件生成且能导出诊断。