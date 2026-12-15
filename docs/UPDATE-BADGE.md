# 更新提示红点与一键更新

本文记录「有更新时在图标上显示红点、点击图标直接更新」的调研与方案。入口后来收敛为「托盘 5 项 + 设置中心」，下面提到的「托盘『更新…』菜单项」已不再存在：红点与一键更新保留在品牌图标上，托盘只剩「桌面脉搏 · 有新版本」提示，更新面板位于设置中心的「更新」分组，见 [托盘菜单与设置中心](TRAY-MENU.md)。入口收起进托盘菜单后（见 [托盘菜单](TRAY-MENU.md)），界面上已经没有任何更新提示，这一版把提示补回来，并把「发现更新 → 下载 → 安装 → 重启」压成一次点击。

## 1. 现状调研

| 位置 | 现状 |
| --- | --- |
| `ui/workspace/UpdateDialog.vue:44-63` | `checkForUpdate()` 用 `@tauri-apps/plugin-updater` 的 `check()`，结果只存在对话框组件里。 |
| `ui/workspace/UpdateDialog.vue:108-112` | 启动 1.8 秒后自动检查一次，但没人订阅结果，窗口标题栏早已没有更新按钮。 |
| `ui/workspace/WorkspaceApp.vue:264,303` | 标题栏只剩品牌标识、导航和「选择文件夹…」，品牌标识是纯装饰 `div`，不可点击。 |
| `src-tauri/src/status/mod.rs:412-444` | 托盘菜单固定写「更新…」，不区分是否有新版本。 |

结论：

1. 更新是否可用这件事只活在对话框内部，外部拿不到，无法渲染红点；
2. 用户只有主动点「更新…」才知道有新版本，属于纯被动；
3. 品牌图标没有点击行为，浪费了最显眼的位置。

## 2. 方案

### 2.1 更新状态单一来源

新增 `ui/shared/updates.ts`，把检查逻辑和状态从对话框里提出来：

```ts
update: Ref<Update | null>   // 当前可用更新，null 表示没有
checking / checked / error    // 检查进度与失败原因
hasUpdate: computed           // 供红点与菜单文案使用
checkForUpdate()              // 检查并更新上面的状态
dropUpdate()                  // 安装开始或失败后释放句柄与红点
startUpdateWatch()            // 主窗口启动 1.8 秒后检查一次（幂等）
```

`UpdateDialog.vue` 与 `WorkspaceApp.vue` 共用这一份状态，避免两处各查一次、各存一份。

### 2.2 图标红点与一键更新

```text
┌──────────────────────────────┐
│ [◉] 桌面脉搏   磁盘分析 状态 …│      [◉] = 品牌图标，右上角红点表示有更新
└──────────────────────────────┘
        │ 点击
        ▼
  更新对话框：立即开始下载并安装，显示进度，完成后自动重启
```

- 品牌图标改为 `<button class="mark-button">`，保留原尺寸与配色，仅增加 hover / focus 反馈；
- 有更新时右上角渲染 `.update-dot`（红点，带 2px 底色描边防糊），`aria-label` 与 `title` 说明「有新版本 vX.Y.Z，点击立即更新」；
- 点击行为：
  - 已知道有新版本 → 打开面板并**立即** `download + install + relaunch`；
  - 还没检查过 → 打开面板检查，一旦发现更新自动继续安装；
  - 没有更新 → 打开面板显示「已是最新版本」，红点不出现。
- 托盘「更新…」与图标点击走同一条 `open(autoInstall = true)` 路径，行为一致。

安装仍保留原有保护：互传或后台服务在运行时会先报错并要求关闭，不会在传输中断网重启。

### 2.3 托盘菜单联动

前端检查出结果后调用新命令 `set_update_available(available)`，Rust 侧：

| 状态 | 托盘菜单项 | 托盘提示 |
| --- | --- | --- |
| 无更新 | 更新… | 桌面脉搏 状态 |
| 有新版本 | 更新 · 有新版本… | 桌面脉搏 · 有新版本 |

菜单与提示由 `status::refresh_menu()` 统一重建，和「延时截图 · N 秒」用的是同一套重建流程，两端一致。

## 3. 数据流

```text
主窗口启动 ──1.8s──▶ checkForUpdate()
                        │
                        ├─ 有更新 ──▶ update 状态 ──┬─▶ 品牌图标红点
                        │                            ├─▶ set_update_available(true)
                        │                            │        └─▶ 托盘菜单「更新 · 有新版本…」
                        │                            └─▶ 更新面板显示 vX.Y.Z
                        └─ 无更新/失败 ──▶ 无红点，菜单保持「更新…」
点击红点/托盘「更新…」 ──▶ open(true) ──▶ 立即安装 ──▶ 重启
```

## 4. 边界与异常

| 场景 | 处理 |
| --- | --- |
| 浏览器预览（非 Tauri） | `isTauri()` 为假，不检查、不显示红点，图标点击只打开面板 |
| 检查失败（离线、超时） | 不显示红点，面板显示 `无法检查更新：…`；托盘菜单保持「更新…」 |
| 下载/安装失败 | 面板显示失败原因，红点随之收起，用户可手动重试 |
| 互传或后台服务运行中 | 复用 `ensureSharingClosed()`，提示先关闭互传，不强制重启 |
| 红点重复触发 | `phase` 与 `checking` 双重守卫，重复点击不会启动第二次下载 |
| 托盘不可用 | `set_update_available` 失败被忽略，红点仍然正常显示 |

## 5. 平台一致性

- 红点、点击行为、菜单文案全部在共用前端代码里，macOS 与 Windows 行为一致；
- 托盘菜单重建使用 `Menu` + `tray.set_menu`，两端相同的 Tauri API；
- 不涉及新的原生依赖，截图快捷键的 Carbon / `RegisterHotKey` 差异不受影响。

## 6. 验证计划

1. `cargo fmt --check`、`cargo check`、`cargo test --bin disklens`。
2. `npm run typecheck`、`npm run ui:build`。
3. 浏览器预览（临时置位红点）确认：红点位置不遮挡图标、hover 有反馈、点击能打开面板。
4. 两端手测：有新版本时红点出现、托盘显示「更新 · 有新版本…」，点击后自动下载安装并重启；无更新时不出现红点，点击显示「已是最新版本」。

内容由AI生成

---
AIGC:
  Label: "1"
  ContentProducer: 001191340100MA8QP9WJ5400000
  ProduceID: 8d2ebab8-5c1f-422a-bb14-7ec1be86e34d:cfeee21c-a051-4acb-be4a-9ae05029493a
  ReservedCode1: ""
  ContentPropagator: 001191340100MA8QP9WJ5400000
  PropagateID: 8d2ebab8-5c1f-422a-bb14-7ec1be86e34d:cfeee21c-a051-4acb-be4a-9ae05029493a
  ReservedCode2: ""
---
