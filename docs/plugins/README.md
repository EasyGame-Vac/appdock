# AppDock 插件文档

本目录按**插件形态**拆分说明，每种形态单独一篇：

| 文档 | 形态 | 清单字段 | 位置 | 典型示例 |
| --- | --- | --- | --- | --- |
| [组件型插件（Widget）](widget.md) | 小组件插件 | `widgets` | 控制台桌面网格卡片 | appdock-plugins 仓库 `plugins/notes`、`plugins/demo` |
| [页面型插件（Page / 插件页）](page.md) | 页面型插件，统一称**插件页** | `pages` | 顶栏页面切换中的完整主内容区 | appdock-plugins 仓库 `plugins/git` |
| [主题型插件（Theme）](theme.md) | 主题型插件 | `themes` | 设置 → 配色主题 | appdock-plugins 仓库 `plugins/theme-aurora` |
| [语言包插件（Locale）](locale.md) | 纯数据语言包 | `locales` | 设置 → 语言 / 插件市场语言包页 | appdock-plugins 仓库 `plugins/locale-zh-tw` |

> 命名约定：产品与文档中统一使用 **插件页（Page）**，不再混用「整页界面 / 全局页面 / 顶级页面」；桌面卡片统一称 **小组件（Widget）**。协议字段仍保留 `pages` / `pageId` / `widgets` / `widgetId`。

## 插件包与清单

一个插件是一个目录，至少包含 `plugin.json`，有界面或进程逻辑时还包含入口程序：

```text
my-plugin/
├─ plugin.json
├─ main.mjs / main.py / plugin.exe   # 有 UI 或 MCP 工具时必需
└─ locales/                          # 纯语言包或附带语言包时提供
   └─ zh-TW.json
```

`plugin.json` 的通用字段：

| 字段 | 必填 | 说明 |
| --- | --- | --- |
| `id` | 是 | 插件唯一 ID，≤64 字符，只允许字母数字、`.`、`_`、`-`，不能以 `core.` 开头 |
| `name` | 是 | 显示名称 |
| `version` | 否 | 版本号，默认 `0.0.0` |
| `description` / `author` | 否 | 展示信息 |
| `apiVersion` | 是 | 当前固定为 `1`；不兼容的协议主版本会直接拒绝加载 |
| `minAppVersion` | 否 | 声明插件使用到的 UI 协议特性所需的最低 AppDock 版本（如 `0.3.2`）；宿主安装 / 更新时会校验，低于要求则拒绝并提示升级 |
| `entry` | 条件必填 | 启动命令数组，例如 `["node", "main.mjs"]`；声明 `widgets`、`pages` 或 `mcpTools` 时必填；纯主题包 / 纯语言包可省略 |
| `widgets` | 形态声明 | 组件型插件声明（见 [widget.md](widget.md)） |
| `pages` | 形态声明 | 页面型插件声明（见 [page.md](page.md)） |
| `themes` | 可选 / 可独立 | 主题声明（见 [theme.md](theme.md)），最多 16 套；可与 `widgets` / `pages` 共存 |
| `locales` | 可选 / 可独立 | 语言标签数组，最多 16 个；对应 `locales/<locale>.json`（见 [locale.md](locale.md)）；纯语言包无需 `entry` |
| `mcpTools` | 可选 | 插件级 MCP 工具声明，最多 16 个；仅已启用插件暴露给宿主 MCP Server |

`mcpTools` 每项字段：

| 字段 | 必填 | 说明 |
| --- | --- | --- |
| `name` | 是 | 1–48 位小写字母、数字或 `_`，插件内唯一；宿主暴露名形如 `appdock_plugin_<plugin>_<tool>` |
| `title` | 否 | 展示标题，≤80 字符，默认同 `name` |
| `description` | 否 | 说明，≤500 字符 |
| `inputSchema` | 否 | JSON Schema 对象，默认 `{"type":"object","properties":{}}` |
| `readOnly` / `destructive` | 否 | 布尔值，不能同时为 `true` |

约束：

- `widgets` 与 `pages` **不能同时声明**；同一个插件只能选择一种 UI 形态。
- 没有 UI（`widgets`、`pages` 均为空）也没有 `mcpTools` 时，至少需要声明一个 `themes` 或 `locales`。
- 声明 `widgets` / `pages` / `mcpTools` 时必须有非空 `entry`；纯主题包与纯语言包不启动外部进程。
- 同一清单内 `widget` / `page` / `theme` 的 `id`、`mcpTools` 的 `name` 分别去重；`locales` 标签规范化后去重。
- **协议兼容性**：`apiVersion` 目前固定为 `1`，但宿主对未知 UI 枚举（如 `variant`、`surface`、图标名）采取严格拒绝以保证错误可见。因此新增 UI 协议字段对旧版宿主是破坏性变更：插件一旦使用新特性（例如 `row` / `tab` 按钮变体、`selected` / `ok-tint` / `danger-tint` 表面），必须在 `plugin.json` 与官方目录索引中同步声明不低于对应客户端版本的 `minAppVersion`；宿主会在安装、更新、预安装入口统一校验，不兼容时直接拒绝并给出原因。官方插件亦应遵循「先发布包含新协议的客户端，再发布依赖该协议的插件」的顺序。

## 通信协议总览

入口进程由宿主按需启动，**每次 render / action / task / mcp 都是一个短进程**；宿主通过 stdin 写入一行 JSON，插件向 stdout 输出 JSON（任务使用 NDJSON）。插件进程不会常驻保存界面状态。

请求通用字段：

| 方法 | 请求字段 |
| --- | --- |
| `render` | `method`, `pluginId`, `state`；组件额外带 `widgetId`、`instanceId`；页面带 `pageId` |
| `action` | `method`, `pluginId`, `action`, `args`, `state`；组件额外带 `widgetId`、`instanceId`；页面带 `pageId` |
| `task` | `method`, `taskId`, `pluginId`, `action`, `args`, `state`；组件带 `widgetId`、`instanceId`，页面带 `pageId` |

- 所有请求都附带只读宿主上下文：`hostVersion`（AppDock 版本）、`locale`（如 `zh-CN`，无法识别时为 `und`）、`themeMode`（`dark` / `light`）。插件可忽略这些字段。
- 组件 `instanceId` 为 `w-<桌面项 id>`，用于区分同一插件的多个实例。
- 插件数据目录通过环境变量 `APPDOCK_PLUGIN_DATA_DIR` 传入（`%APPDATA%\AppDock\plugin-data\<pluginId>`，开发版为 `%APPDATA%\AppDockDev\plugin-data\<pluginId>`），与安装目录分离，更新/卸载不删除数据。
- 进程超时：`render` 10 秒、`action` 30 秒、`task` 600 秒、`mcp` 15 秒；超时会 kill 并展示明确错误。

### 响应字段

`render` / `action` 成功响应：

```json
{ "ok": true }
```

- `render`：可返回 `ui`（声明式 UI 树）、`messages`、页面可返回 `topbar` 与 `menus`。
- `action`：可返回 `toast`、`ui`（省略则宿主自动重新 render）、`state`（输入框状态补丁，字符串写入 / `null` 清空）、`messages`、`task`、页面 `topbar` 与 `menus`；同时返回 `ui` 但未带 `topbar` / `menus` 时会清空旧的顶栏工具栏 / 菜单。
- 失败：支持结构化错误字段：
  ```json
  {
    "ok": false,
    "error": "仓库存在未解决冲突",
    "code": "git_conflict",
    "retryable": false,
    "details": { "files": ["README.md"] }
  }
  ```
  - `error`：给人看的明确原因（缺失/为空时为兜底文案）；
  - `code`：可选机器可读错误码，1–64 位字母数字或 `_`、`-`、`.`；
  - `retryable`：可选布尔值，表示是否适合重试；
  - `details`：可选任意 JSON 细节；
  - 宿主展示错误时，有 `code` 会显示为 `[code] error`；非法 `code` / `retryable` 类型会作为协议错误暴露。
  - action 失败由宿主统一以全局通知呈现（右下角 Toast + 活动中心记录，见「插件生命周期与刷新」），不在组件/页面内渲染。
- 非零退出码 / stderr / 超时 / 非法 JSON 同样在界面中展示明确错误，不会静默跳过。

### 输入框状态

- `input` 节点的 `key` 是宿主输入状态键；首次出现时用节点 `value` 初始化，之后由宿主持有。
- 请求中的 `state` 是当前所有输入框 `{ key: 文本 }` 的快照。
- `action` 返回的 `state` 是补丁，不是全量覆盖；例如 `{"commitSummary": "", "note": null}` 会清空输入框。
- 输入节点可选 `submitAction` / `submitArgs`（回车提交）和 `changeAction` / `changeArgs` / `changeDelayMs`（停止输入后自动派发的防抖后台 action）。

### 消息与流式任务

- `messages`：最多 8 条，进入活动中心；字段 `key?`、`level`（`info` / `success` / `warn` / `error`）、`title`（必填，≤120 字符）、`body?`（≤2000 字符）、`actions?`（最多 4 条 `{label, action, args?}`）。
- `task`：`{ title, subtitle?, action, args?, cancelable? }`；宿主随后用 `method: "task"` 启动插件进程，插件逐行输出 NDJSON：
  - `{"event":"progress","progress":0.5,"message":"..."}`
  - `{"event":"log","text":"..."}`
  - `{"event":"done","message":"...","toast":"..."}` 或 `{"event":"error","error":"...","code":"...","retryable":false,"details":{...}}`
- 任务完成/失败/取消都会写入活动中心；超时 600 秒，取消会协作式终止子进程。`error` 事件支持与 `{ "ok": false }` 相同的结构化 `code` / `retryable` / `details` 字段。

### 插件级 MCP 工具

在 `plugin.json` 声明 `mcpTools` 后，宿主会把启用插件的工具注册到 AppDock 内置 MCP Server（对外工具名为 `appdock_plugin_<plugin>_<tool>`）。AI 调用时宿主以 `method: "mcp"` 启动插件进程：

```json
{
  "method": "mcp",
  "pluginId": "notes.notes",
  "tool": "list_notes",
  "args": { "item_id": 3, "widget_id": "notes" },
  "hostVersion": "0.3.1",
  "locale": "zh-CN",
  "themeMode": "dark"
}
```

插件返回：

```json
{ "ok": true, "result": { "notes": [] } }
```

- `tool` 必须是该插件 `mcpTools` 中声明的 `name`；`args` 必须是 JSON 对象（省略时宿主传 `{}`）。
- 超时 15 秒；失败响应使用与其他方法一致的结构化错误字段。
- 插件被禁用或不存在时，宿主 MCP 工具列表中不暴露该插件的工具，调用也会返回明确错误。
- 示例见 `appdock-plugins` 仓库 `plugins/notes/plugin.json` 的 `list_notes` / `create_note` / `write_note`。

### 插件页顶栏菜单 `menus`

页面型插件可在 `render` / `action` 响应中返回 `menus`（最多 8 个菜单，仅当前激活插件页显示于页面切换器附近）：

```json
{
  "menus": [
    {
      "key": "file",
      "title": "File",
      "items": [
        { "label": "Open", "action": "open" },
        { "label": "Auto save", "action": "toggleAutoSave", "checked": true },
        { "separator": true },
        { "label": "Close", "action": "close", "disabled": true }
      ]
    }
  ]
}
```

- 菜单 `title` ≤24 字符；`key` 可选，默认取 `title`，必须满足合法 id。
- 每菜单最多 32 项；`{ "separator": true }`（或 `"type": "separator"`）为分隔线；菜单项字段：`label`（≤48 字符）、`action`（≤128 字符）、可选 `args` 对象、`disabled`、`checked`。
- 点击菜单项派发对应 `action`；点击外部 / Esc / 切换页面关闭菜单。

## 声明式 UI 节点

插件返回 `ui` 是一棵 JSON UI 树，由宿主用 AppDock 原生组件绘制；插件不直接接触 HTML/CSS/原生代码。

### 布局与基础节点

- `col` / `row`：布局容器。字段：`gap`、`align`、`justify`、`wrap`（仅 row）、`grow`、`width`、`height`、`padX`、`padY`、`radius`、`scroll`、`surface`（`card` / `panel` / `muted` / `header` / `bar` / `selected` / `ok-tint` / `danger-tint`；`bar` 用于顶栏面板且不裁剪下拉浮层，`selected` 用于列表选中行，`ok-tint` / `danger-tint` 用于正向 / 负向差异行；后三者需较新客户端支持）、`children`。
- `spacer`：占位。
- `divider`：横向分隔线；`vdivider`：纵向分隔线。
- `split`：可拖拽分隔条，字段 `key`、`orientation`（`vertical` / `horizontal`）、`value`、`min`、`max`、`action?`、`args?`、`children`（必须恰好 2 个子节点）。`vertical` 调整第一个子节点宽度，`horizontal` 调整第二个子节点高度；拖拽结束携带 `value` 派发 `action` 持久化。
- `text`：`text`、`tone`、`size`（`body` / `small` / `micro` / `title`）、`grow`、`truncate`、`wrap`、`maxLines`、`mono`、`background`、`markdown`（`true` 时按轻量 Markdown 渲染：标题、列表、任务项、引用、表格、分隔线、删除线、行内代码；`[标签](url)` / `<https://…>` / 裸 `https://…`（GitHub 风格 autolink）链接可点击打开；代码围栏按声明语言做语法高亮；支持独立图片 `![alt](src)` / `<img>`，来源支持 http/https 异步加载、data URI、`file://` / 本地路径以及相对插件数据目录的路径；支持脚注 `[^id]` 与 `[^id]: 说明`，引用可点击跳转、脚注可点击返回；支持安全的内联 HTML 子集与常见块级标签 `p` / `div` / `h1`–`h6` / `hr` / `blockquote` / `ul` / `ol` / `li`，`script` / `style` / 注释会被忽略）。
- `badge`：`text`、`tone`、`dot`。
- `icon`：`name`、`size`、`tone`（名称必须在图标白名单内）。
- `progress`：`value`（0..1）、`tone`。

### 交互节点

- `input`：`key`、`value`、`placeholder`、`label`、`multiline`、`submitAction`、`submitArgs`、`changeAction`、`changeArgs`、`changeDelayMs`、`grow`、`markdown`、`compact`（单行紧凑轻量样式，更矮/无重边框）
  - 多行且 `grow: true` 时铺满剩余高度（适合笔记类组件）
  - 多行且 `markdown: true` 时启用编辑态 Markdown 实时排版：标题、列表、引用按行 blocks 渲染（`## 标题` 显示为较大加粗的标题、`- 项` 显示为圆点列表项、`1. 项` 显示为编号列表项、`> 引用` 显示左侧竖线），粗体 / 斜体 / 删除线 / 行内代码 / 链接等行内 marks 直接生效；对应原始 Markdown 分隔符在显示时隐藏，代码围栏与分隔线保留原文并使用弱化色，任务列表渲染为复选框（`- [ ]` / `- [x]`，兼容 `- []`），已完成项正文弱化并加删除线，点击复选框可切换原文状态，文本内容本身始终不变。列表 / 引用 / 任务项内按回车会沿用当前格式继续（任务项续写为未完成 `- [ ] `），空列表项回车退出列表；行首退格会退出标题 / 引用 / 列表 / 任务或减少嵌套列表层级
  - `changeDelayMs` 范围 100–10000，默认 600
- `button`：`key`、`label`（可访问名称 / 按钮文字，`iconOnly` 时仍作为可访问名称）、`icon`、`iconOnly`（仅显示图标，28×28 方形按钮，需提供 `icon`）、`tone`、`disabled`、`action`、`args`、`grow`、`growWeight`（`grow: true` 时权重 0..10，默认 1）、`primary`、`align`（`start` / `center`）、`variant`（`default` / `segment` 段式控件 / `row` 扁平列表行 / `tab` 下划线标签页；`row` / `tab` 需较新客户端支持）、`caption`（段式控件副标题，≤32 字符）、`divider`（段式控件左分隔线）
- `checkbox`：`key`、`checked`、`label`、`action`、`args`、`disabled`
  - 宿主会先乐观翻转视觉状态，插件成功返回权威 UI 后覆盖；失败回滚并显示错误
- `dialog`：页面内模态弹窗，`key`、`title`（必填）、`icon?`、`tone`、`width`（320–900，默认 560）、`dismissAction?`、`dismissArgs?`、`children`
  - 宿主渲染遮罩、标题栏、关闭按钮；支持点击遮罩 / 关闭按钮 / Esc（需提供 `dismissAction`）；正文布局照常渲染在弹窗后方
- `select`：下拉选择框，`key`、`value`、`placeholder`、`action`、`args`、`options`、`grow`、`growWeight`、`variant`（`default` / `segment` / `row` / `tab`；`row` / `tab` 需较新客户端支持）、`caption`、`disabled`
  - 每个选项：`value`、`label`、`badge?`、`tone`、`icon?`、`disabled`、`args?`
  - 选择时宿主合并节点 `args` + `value` + 选项 `args` 后派发 `action`；点击外部关闭

`tone` 取值：`default` / `muted` / `ok` / `warn` / `danger` / `accent` / `header` / `header-muted`。

### 限制

- 单棵 UI 树：最多 1600 个节点、最多 12 层嵌套（节点上限需较新客户端支持）
- 单文本 ≤4096 字符
- `input.value` ≤128K 字符（长文本输入，如笔记）
- `action` 响应 `state` 补丁值必须是字符串或 `null`
- 进程 stdout ≤1 MB、stderr ≤64 KB
- 未知节点类型 / 未知 icon / 非法字段按协议错误拒绝，不静默忽略

### v1 契约测试

- `crates/appdock-core/tests/plugin_contract.rs` 与 `tests/fixtures/plugin-contract/` 固定了组件 / 插件页 / 主题清单、`render` 响应、`action` 响应、结构化错误和 `task` NDJSON 事件样例；
- 宿主解析器必须持续通过这些 fixture；修改插件协议时必须同时更新文档、fixture/契约测试并按版本策略处理兼容性。

## 插件生命周期与刷新

- 宿主发现插件目录后校验清单；无有效清单的目录保留错误条目，便于界面展示。
- 组件按 `refreshSecs` 自动重新 `render`；`0` 表示不自动刷新（手动/动作触发）。
- 页面/组件每次 `action` 成功返回 `ui` 时直接替换渲染状态；未返回 `ui` 时自动重新 render。
- 页面后台操作超过 0.35 秒显示不占布局的「正在处理操作」浮层；组件显示覆盖式的「正在处理操作」胶囊（绝对定位，不占布局、不把内容顶开）；后台输入防抖 action 不显示 pending 也不禁用输入。
- 同一实例同一时间串行执行 action；过期 `seq` 响应会被丢弃，避免旧结果覆盖新状态。
- **失败统一走全局通知**：widget 与页面的 action 失败不再在组件卡片内 / 页面内渲染错误条，而是由宿主弹出右下角 Toast（warn，摘要为「{插件名} 操作失败：{错误}」）并写入活动中心（`plugin-action-error-{plugin_id}-{action}`，Error 级）；组件 / 页面内只保留数据状态类温和提示（如刷新失败时显示「使用的是上次结果」的 warn 提示）。
- 成功 Toast、错误 Toast 与活动中心记录都保留在通知通道里，便于追溯。

## 安装、目录与数据

```text
%APPDATA%\AppDock\                  发布版数据目录（开发版为 %APPDATA%\AppDockDev\）
├─ plugins\<plugin-id>\          已安装插件（plugin.json + 入口文件）
├─ plugin-data\<plugin-id>\      插件私有数据（APPDOCK_PLUGIN_DATA_DIR）
├─ plugin-sources.json           GitHub 安装来源（repo/ref/subdir/version）
├─ plugin-preinstalled.json      已处理过的预安装插件 ID（用户卸载后不重复安装）
├─ plugins.ini                   禁用插件列表
├─ plugin-index-cache.json       官方目录索引缓存
├─ plugin-explore-cache.json     GitHub topic 探索缓存
├─ plugin-add-sources.json       添加插件扫描来源记录
├─ locales\<locale>.json         外部语言包
├─ console.ini                   控制台桌面项（含 plugin=<id>:<w>:<h>:<plugin_id>:<widget_id>）
└─ settings.ini                  偏好设置（含 plugin_theme=<plugin_id>:<theme_id>、language=）
```

- 插件搜索目录：`APPDOCK_PLUGIN_DIRS` → 默认插件目录 `%APPDATA%\AppDock\plugins`（开发版为 `%APPDATA%\AppDockDev\plugins`）。添加插件统一在「插件管理 → 添加插件」中输入本地目录或 GitHub 地址扫描，扫描出的插件进入待添加列表并按本机版本显示状态；所有输入过的来源（包括扫描失败或无效的输入）都会保存为扫描记录（`%APPDATA%\AppDock\plugin-add-sources.json`，开发版对应 `AppDockDev`），下次启动后首次打开添加插件时按原顺序逐个扫描并展示结果，同一会话内再次打开直接复用上次结果，可点击「刷新来源」手动重扫；不会加入本地插件目录或自动加载未添加插件。本地来源确认添加后复制到受管插件目录。
- 官方目录：默认读取 `https://raw.githubusercontent.com/EasyGame-Vac/appdock-plugins/main/index.json`（可用 `APPDOCK_PLUGIN_INDEX_URL` 覆盖）；多插件仓库根目录用 `appdock-plugins.json`，单插件仓库根目录直接放 `plugin.json`。
- 本仓库 `plugins/` 的插件（`weather.forecast`、`crypto.ticker`、`stock.ticker`、`system.monitor`、`finance.tools`、`portfolio.tracker`、`price.alerts`）同步收录在官方仓库 `EasyGame-Vac/appdock-plugins` 的 `plugins/` 下，并在 `appdock-plugins.json` 与 `index.json` 登记；客户端仓库保留源码，官方仓库为可安装/可更新副本（两处 `main.mjs` / `plugin.json` 需保持一致）。
- 官方笔记插件 `notes.notes` 与极光主题插件 `theme.aurora` 位于 `EasyGame-Vac/appdock-plugins` 仓库的 `plugins/notes`、`plugins/theme-aurora`。客户端仓库根目录的 `preinstall-plugins.json` 是预安装插件列表，每项只记录 `id` 与 GitHub 插件地址（如 `https://github.com/EasyGame-Vac/appdock-plugins/tree/main/plugins/notes`、`https://github.com/EasyGame-Vac/appdock-plugins/tree/main/plugins/theme-aurora`），不内嵌插件源码；启动时后台拉取并安装尚未安装的条目，成功后写入 `plugin-preinstalled.json`，用户之后卸载不会在每次启动时被重新安装。安装来源记录进 `plugin-sources.json`，后续可正常检查更新；预装的主题仍需在设置 → 配色主题中选择。

## 示例速查

- **组件型（无自定义进程状态 → 有自定义数据）**：
  - `EasyGame-Vac/appdock-plugins` 仓库 `plugins/notes`：多行输入、防抖自动保存、实例隔离、旧 `note-*.txt` 导入
  - `EasyGame-Vac/appdock-plugins` 仓库 `plugins/demo`：计数、按钮、活动中心消息、流式导出任务
- **页面型（插件页）**：
  - `EasyGame-Vac/appdock-plugins` 仓库 `plugins/git`：Git 工作台，顶栏工具栏、多仓库、`dialog` 弹窗、`select` 下拉、乐观 checkbox、输入防抖
  - `EasyGame-Vac/appdock-plugins` 仓库 `plugins/finance.tools`：定投/复利/汇率/日历计算器，`changeAction` 实时防抖、`variant: "tab"`、`progress`
  - `EasyGame-Vac/appdock-plugins` 仓库 `plugins/portfolio.tracker`：持仓记账、CSV 导入、多币种折算与只读钱包余额
  - `EasyGame-Vac/appdock-plugins` 仓库 `plugins/price.alerts`：价格上限/下限/涨跌幅阈值提醒，`messages` + `task` 批量检查
- **主题型**：
  - `EasyGame-Vac/appdock-plugins` 仓库 `plugins/theme-aurora`：纯主题清单，无入口进程
- **语言包型**：
  - `EasyGame-Vac/appdock-plugins` 仓库 `plugins/locale-zh-tw`：纯数据繁體中文语言包，可在插件市场「语言包」页一键安装
- **MCP 工具**：
  - `EasyGame-Vac/appdock-plugins` 仓库 `plugins/notes`：在声明式小组件之外通过 `mcpTools` 暴露 `list_notes` / `create_note` / `write_note`

更早的 v1 协议设计记录见 [../plugin-system.md](../plugin-system.md)。
