# 应用趋势的异常增长提醒

在已有的「应用趋势」页之上，加一层判断与提醒：某个应用的占用在窗口期内涨过阈值时，页面标出来，并按设置发一次系统通知。阈值、窗口与开关都在设置面板里。

## 1. 现状调研

| 位置 | 现状 | 结论 |
| --- | --- | --- |
| `src-tauri/src/trends.rs` | 已经有每日快照、今天 / 7 天 / 30 天增量与报告结构，但只返回数字。 | 判断可以就在报告里做，不需要另存一份「异常表」。 |
| `src-tauri/src/settings.rs` | `CaptureSettings` 只有截图三项，`save_*` 命令各自落盘同一个 `capture-settings.json`。 | 加一个 `trends` 段落即可，旧文件靠 `#[serde(default)]` 补默认值。 |
| `src-tauri/Cargo.toml` | 没有通知能力：`tauri-plugin-dialog/updater/process/autostart/log/single-instance`，没有任何 notification 插件或原生通知代码。 | 系统通知需要新增能力。 |
| `ui/workspace/SettingsDialog.vue` | 已有「截图快捷键 / 延时截图 / 保存与输出 / 通用 / 截图入口」五个分区。 | 新增一个「应用趋势提醒」分区，沿用同样的 `delay-row` 排布。 |
| 全项目 | 没有任何「已提醒过」的去重记录。 | 提醒必须按天去重，否则每次启动都会弹。 |

**通知实现的选择**（本轮实测）：

| 方案 | 取舍 |
| --- | --- |
| `tauri-plugin-notification`（选定） | 桌面端一次接入两端可用；Rust 侧有 `NotificationExt::notification().builder().title/body/show()`，桌面端 `request_permission()` 直接返回已授权，不需要 JS 权限流程。底层 macOS 走 `objc2-user-notifications`、Windows 走 WinRT toast。 |
| 自己写原生桥（macOS `NSUserNotification` / Windows `Shell_NotifyIcon` 气泡） | 少一个依赖，但要维护两套平台代码，且 Windows 气泡需要托盘句柄；收益不抵成本。 |
| 只在页面里提示 | 最省事，但用户不看那一页就永远收不到提醒，等于没做。 |

已知限制（写进文档也写进界面提示）：Windows 开发版（未安装）通知的标题会显示为 PowerShell 或脚本名，这是 WinRT toast 需要已安装应用标识导致的，安装版正常。macOS 首次通知若被系统拒绝，需要到「系统设置 → 通知」里手动允许。

## 2. 判定口径

- **只看正向增长**：窗口期增量为正且 ≥ 阈值才提醒。减少不提醒（那是清理页关心的事）。
- **窗口期**：7 天（默认）或 30 天，基准沿用页面口径「不晚于目标日的最新快照」；没有基准的应用**不提醒**，理由与页面一致——新应用一出现就报警是噪音。
- **阈值**：1–500 GB 整数，默认 5 GB。比较对象是「窗口期增量」，不是当前占用。
- **判定时机**：只在一次测量产生新快照后判定（手动「现在量一次」或启动后的后台采样）。打开页面读历史时也会带上判定结果，但不会重复发通知。

## 3. 去重

`app-trends.json` 增加 `notified_day`（儒略日序号）：

- 同一天最多通知一次，不论手动还是后台触发。
- 次日重新计算；如果异常仍在，再通知一次（一天一条，不会刷屏）。
- 页面里的标记不受去重影响，始终显示当前判定结果。

## 4. 设置项

`capture-settings.json` 新增一段（旧文件缺字段时取默认）：

```json
"trends": { "alert": true, "notify": false, "threshold_gb": 5, "window_days": 7 }
```

| 字段 | 默认 | 说明 |
| --- | --- | --- |
| `alert` | `true` | 在应用趋势页标记超过阈值的应用 |
| `notify` | `false` | 发系统通知。默认关：用户明确打开后才会打扰 |
| `threshold_gb` | `5` | 窗口期增量阈值，1–500 |
| `window_days` | `7` | 7 或 30，其他值回落到 7 |

后端 `save_trends_setting` 命令做夹取与校验，前端只负责提交。

## 5. 界面

### 设置面板

```text
应用趋势提醒
[ ] 标记 7 天增长超过 [5] GB 的应用
[ ] 同时发系统通知（Windows 开发版标题会显示 PowerShell）
```

- 阈值输入失焦即保存，窗口用下拉（7 天 / 30 天）。
- 关闭「标记」时阈值与通知一并置灰，但仍保留数值。

### 应用趋势页

- 有异常时页面顶部出现一条提示带：`3 个应用 7 天增长超过 5 GB：ToDesk · +38 GB、Docker · +22 GB…`。
- 对应行的名称前加一个小三角/圆点，`data-alert="true"`，鼠标悬停显示 `7 天 +38 GB ≥ 5 GB`。
- 无异常时不占位置，不显示空提示。

### 通知文案

```text
桌面脉搏 · 应用占用增长
3 个应用 7 天增长超过 5 GB：ToDesk +38 GB、Docker +22 GB、飞书 +1.1 GB
```

最多列 3 个，其余写「等 N 个」。

## 6. 点通知回到应用趋势页

- 插件侧：`app.notification().on_action(handler)` 注册 Rust 处理；注册后插件才会要求系统回报点击（`tap`），否则通知只是静默弹窗。
- 命中 `tap` / `default` 时调用 `status::open_trends()`，它复用托盘菜单的 `open_main_panel`：先唤起并聚焦主窗口，再派发 `disklens-open-trends`。
- 主窗口 `WorkspaceApp.vue` 监听该事件并 `switchPage('trends')`。托盘右键菜单也加了「应用趋势…」，与通知点击走同一个事件，两条入口行为一致。
- 通知关闭（不是点击）不触发任何跳转；一天一次的去重只影响通知，不影响页面里的标记。

## 7. 验证

1. `cargo test`：阈值边界（等于阈值算命中）、关闭标记时为空、无基准不提醒、30 天窗口用 30 天基准、`notified_day` 去重、设置夹取（0 → 1、999 → 500、窗口 8 → 7）。
2. `cargo clippy --all-targets` 无警告，`cargo fmt --check` 通过。
3. `npm run typecheck`、`npm run ui:build` 通过；浏览器预览提示带、行标记、设置分区的禁用态。
4. 真机：把阈值调到 1 GB 后手动量一次，确认页面标记出现且只弹一次通知；再次量不弹；点通知能唤起主窗口并落在应用趋势页；托盘「应用趋势…」行为相同。

## 8. 不做

- 不做常驻实时监控（一天一条快照足够回答「越用越大」）。
- 不做按应用单独阈值、不做通知点击跳转到应用趋势页（后续如果要，走托盘菜单事件即可）。
- 不删除、不移动任何应用目录。