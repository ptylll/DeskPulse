# 科技感配色：四套可切换主题

在原有雾银紫 / 玄岩铜 / 靛夜蓝 / 深松绿之外，新增四套面向「科技感」的配色：**深夜霓虹**（neon）、**玻璃偏振**（glass）、**终端仪表**（mint）、**极光岩板**（aurora）。四套都有深色与浅色两种形态，跟随「外观」里的深/浅/跟随系统切换。

入口：主窗口右上角齿轮（或 `⌘,` / `Ctrl+,`）打开设置中心，在「主题」分组里选配色。切换立即生效，选择存在 `localStorage` 的 `disklens.palette`，重启保留。

## 1. 与原有实现的关系

- 配色仍写在 `ui/shared/palettes.css`，用 `:root[data-palette="…"]` 覆盖颜色变量，原有四套一行未改。
- 但只换颜色不足以做出科技感，所以 `ui/shared/style.css` 的 `:root` 增加了一组**材质 token**（`--panel-radius`、`--glow`、`--panel-blur`、`--num-font`、`--page-deco`、`--ring-sheen` 等），默认值等于改动前的观感，只有新配色会改写它们。详见 [界面尺寸与字号系统](UI-SYSTEM.md) 2.3 节。
- `ui/shared/theme.ts` 的 `palettes` 数组加了四项，主题对话框自动多出这四张卡（2 列布局，8 项 4 行）。

## 2. 四套配色

| | 深夜霓虹 | 玻璃偏振 | 终端仪表 | 极光岩板 |
| --- | --- | --- | --- | --- |
| id | `neon` | `glass` | `mint` | `aurora` |
| 深色主色 | `#3ed8ff` | `#8fb8ff` | `#3ff0a4` | `#b79bff` |
| 深色底 | `#090c11` | `#0b0f16` + 三处径向光 | `#07110c` | `#0d0f13` + 极光径向光 |
| 浅色主色 | `#0d7d9f` | `#2b68dd` | `#0b8a5c` | `#6a4ad6` |
| 面板圆角 | 13px | 16px | 7px | 14px |
| 控件圆角 | 8px | 9px | 5px | 8px |
| 底纹 | 32px 网格（5.5% 青色） | 三处彩色径向光 | 4px 扫描线（4%） | 三处极光径向光 |
| 材质 | 发光焦点（1px 描边 + 18px 外发光） | 面板 62% 透明 + `blur(26px)` | 小圆角 + 等宽读数 | 面板边缘渐变发丝线（`--ring-sheen`） |
| 数字字体 | 等宽 | 系统 | 等宽 | 等宽 |

### 2.1 深夜霓虹 Neon Grid

近黑蓝底 + 单一青色信号。选中态与主按钮带同色外发光，页面与地图面板铺 32px 冷光网格，读数和快捷键切等宽字体。科技感来自「电子仪器」三件套：发光焦点、网格、等宽读数。双端完全一致，无渲染依赖。

### 2.2 玻璃偏振 Liquid Glass

macOS Tahoe 的材质语言：面板 62% 透明 + `backdrop-filter: blur(26px) saturate(150%)`，边线转白，圆角放大到 16px，窗口底部透出蓝紫径向光。侧栏、地图、对话框、导航容器都吃这层玻璃。老 WebView2 不支持 `backdrop-filter` 时，`@supports not` 分支会把面板退回不透明实色，不会叠成一团。

### 2.3 终端仪表 Terminal Mint

墨绿黑 + 荧光薄荷，圆角收到 5–7px，页面叠 4px 一行的扫描线，读数等宽。只把数字与标签切等宽，界面正文仍是系统无衬线 —— 预览阶段试过全站等宽，中文等宽字重偏单薄、Windows 回退链不可控，正式落地只保留了数字部分。

### 2.4 极光岩板 Aurora Slate

石墨灰底 + 紫罗兰强调，科技感放在边缘：页面三处径向极光 + 地图面板一圈 1px 渐变发丝线（`--ring-sheen` 用 conic-gradient 加 mask 挖空）。正文对比度四套里最高，白天投影也不吃力。

## 3. 落点

| 改动 | 文件 |
| --- | --- |
| 材质 token 与通用样式接入 | `ui/shared/style.css`（`--panel-radius`、`--line-strong`、`--glow`、`--chip`、`--panel-blur`、`--num-font`、`--page-deco`、`--ring-sheen`） |
| 四套配色（深/浅）与降级分支 | `ui/shared/palettes.css` |
| 主题列表 | `ui/shared/theme.ts` |
| 地图面板、侧栏、目录项、瓦片 | `ui/workspace/workspace.css` |
| 指标卡圆角与读数 | `ui/shared/monitor-metrics.css` |
| 菜单栏弹窗卡片 | `ui/monitor/status.css` |

## 4. 边界与验证

- 底纹只铺 `body.main-window`、`body.capture-workbench` 和地图面板；`body.overlay`（选区覆盖层）与 `body.pin-view`（贴图窗口）保持透明干净，不受配色影响。
- `--page-deco` 必须是合法的 `background-image` 值：位置与尺寸放 `--page-deco-size`，不能把 `background` 简写片段塞进去，否则整条声明失效、底纹消失。
- 系统标题栏配色走 `syncWindowCaption`，它只接受 `#rrggbb`，四套配色的 `--page` / `--text` 都是十六进制，Windows 标题栏能跟上。
- 已在 Windows 开发环境验证：`npm run typecheck`、`npm run ui:build` 通过；浏览器预览逐套切换确认网格、扫描线、毛玻璃、极光描边与深浅两态渲染正常，老浏览器降级分支不报错。
- 仍需 macOS 真机确认：玻璃偏振在 WKWebView 的 `backdrop-filter` 表现，以及四套配色下交通灯与标题栏的对比度。