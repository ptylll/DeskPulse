# 系统标题栏与主题配色

本文记录窗口标题栏的最终做法：**保留系统标题栏与系统自带的「收起 / 最大化 / 关闭」三个按钮**，同时让这条标题栏的颜色跟随应用主题，换主题、换配色时立即同步。

## 1. 调研过程

| 方案 | 结果 |
| --- | --- |
| 自绘标题栏（`decorations: false` + 前端画按钮） | 已实现并实机验证可用，但窗口会失去系统标题栏与系统按钮，属于「去掉」而不是「对齐」。 |
| **保留系统标题栏，只上色** | 采用。系统按钮、双击最大化、贴边吸附、窗口阴影全部保留，视觉上的不一致只出在颜色上。 |

上一版的无边框改动已完整回退：删除 `src-tauri/src/chrome.rs`、`src-tauri/native/chrome.m`、`ui/shared/WindowControls.vue`，header 不再挂 `data-tauri-drag-region`，`capabilities/default.json` 里为自绘按钮加的 `core:window:*`、`core:event:*` 权限一并撤回。

## 2. 方案

### 2.1 标题栏颜色

```text
主窗口（Windows）
┌─────────────────────────────────────────────┐
│ [图标] 桌面脉搏                    —  □  ✕   │ ← 系统标题栏，颜色 = 主题 --page
├─────────────────────────────────────────────┤
│ [图标•] 桌面脉搏   磁盘分析 状态 互传  …     │ ← 应用 header，颜色 = 主题 --page
```

- 颜色来源是**当前主题变量**，不是硬编码：标题栏取 `--page`、标题文字取 `--text`。
- 每次 `applyTheme()` 都会把当前值上报：启动、切换浅色/深色、切换配色、系统主题变化、窗口重新获得焦点。
- `set_app_theme`（原生外观）切换后再补一次上报，避免 `set_theme` 重置标题栏属性。

### 2.2 原生实现

`src-tauri/src/caption.rs`，命令 `set_window_caption(window, caption, text, dark)`：

| 平台 / 版本 | 处理 |
| --- | --- |
| Windows 11（22000+） | `DwmSetWindowAttribute` 的 `DWMWA_CAPTION_COLOR` + `DWMWA_TEXT_COLOR` 精确上色 |
| Windows 10 | 只支持深浅：`DWMWA_USE_IMMERSIVE_DARK_MODE` |
| macOS / 其他 | 命令为 no-op（macOS 的标题栏由系统按外观自动配色） |

- 颜色格式 `#rrggbb` 在 Rust 侧转成 `COLORREF`（`0x00BBGGRR`），非法值直接跳过，不影响主题本身。
- 命令作用于**调用它的那个窗口**，所以截图工作台窗口也会同步上色。

### 2.3 前端接线

`ui/shared/theme.ts`：

```ts
function applyTheme() {
  ...                       // 写入 data-theme / data-palette
  syncWindowCaption(theme);  // 读取 --page / --text 并上报
}
```

- `themeColor(name, fallback)`：用 `getComputedStyle` 取真实变量值，取不到时回落到内置的深浅兜底色。
- `syncNativeTheme()` 在 `set_app_theme` 成功后再次上报。
- `changePalette()` 也会重新上报，配色变化同样生效。
- 只在 Windows 且处于 Tauri 环境时调用，浏览器预览不会发请求。

## 3. 边界与异常

| 场景 | 处理 |
| --- | --- |
| Windows 10 或系统版本不支持上色 | 属性调用失败被忽略，回落到深/浅标题栏 |
| 浏览器预览 | `isWindows && window.__TAURI__` 不满足，不调用 |
| 主题变量缺失或格式异常 | 使用内置兜底颜色 |
| 切换主题后窗口失焦再回来 | `focus` 监听重新上报，保持与主题一致 |
| 截图工作台等其它窗口 | 各自在 `applyTheme()` 时给自身上色 |

## 4. 验证

1. `cargo fmt --check`、`cargo check`、`cargo test --bin disklens`（含 `colorref` 解析用例）。
2. `npm run typecheck`、`npm run ui:build`。
3. Windows 实机（copper 浅色主题）截屏核对：系统标题栏底色为 `#f3ede5`（= `--page`），与应用 header 连成一片；`— □ ✕` 仍是系统按钮，关闭按钮 hover 变红。
4. 切换配色/深浅后标题栏立即变色（同一条上色命令，每次 `applyTheme` 都会重新上报）。

内容由AI生成

---
AIGC:
  Label: "1"
  ContentProducer: 001191340100MA8QP9WJ5400000
  ProduceID: e770d7a5-5252-4acb-8b81-d0f8261c82ad:a57ee852-7679-4f2f-95b5-3b5e8d98e50f
  ReservedCode1: ""
  ContentPropagator: 001191340100MA8QP9WJ5400000
  PropagateID: e770d7a5-5252-4acb-8b81-d0f8261c82ad:a57ee852-7679-4f2f-95b5-3b5e8d98e50f
  ReservedCode2: ""
---
