# 页面型插件（Page / 插件页）

页面型插件提供占据 AppDock 主内容区的完整功能界面，统一称为**插件页**（Page）。它在顶栏的页面切换入口中出现（与「控制台」「软件库」同级），拥有自己的 `render / action / task` 会话、顶栏工具栏和刷新周期。

> 命名约定：中文统一「插件页」，形态说明用「页面型插件（Page）」；不使用「整页界面 / 全局页面 / 顶级页面」等混用说法。桌面网格卡片见 [widget.md](widget.md)。

## 1. 清单（`plugin.json`）

在 `plugin.json` 中声明 `pages` 数组；不能同时声明 `widgets`（同一插件只能选择一种 UI 形态）。同一插件可以声明多个页面（每个页面有独立 `id` / 标题 / 图标）。

```json
{
  "id": "git.projects",
  "name": "Git 项目",
  "version": "1.9.0",
  "description": "轻量本地 Git 工作台",
  "author": "AppDock",
  "apiVersion": 1,
  "entry": ["node", "main.mjs"],
  "pages": [
    {
      "id": "git",
      "title": "Git 项目",
      "description": "Git 项目管理：工作台、仓库管理与历史分支",
      "icon": "code",
      "refreshSecs": 15,
      "fill": true
    }
  ]
}
```

字段说明：

| 字段 | 必填 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `id` | 是 | — | 插件内唯一合法 id（字母数字、`.`、`_`、`-`） |
| `title` | 是 | — | 顶栏页面入口标题 |
| `description` | 否 | `""` | 页面说明 |
| `icon` | 否 | `sparkle` | 顶栏页面图标，必须在图标白名单内 |
| `refreshSecs` | 否 | `0` | 自动重新 `render` 间隔，0 表示不自动刷新（0..=3600 秒） |
| `fill` | 否 | `false` | `true` 时宿主给页面一个占满剩余高度、不滚动的容器，由插件自己用 `scroll` 控制滚动区域；`false` 时页面外层提供滚动容器 |
| `shortcuts` | 否 | `[]` | 页面级键盘快捷键，最多 32 项；每项 `{ "chord": "mod+z", "action": "undo", "args": {} }`，`chord` 使用 Rune 和弦写法（`mod` 在 Windows/Linux 为 Ctrl），命中时宿主向该插件页派发 `action` |

布局节点的点击动作还支持可选 `focus`（输入框 key）：`{ "action": "selectCell", "args": {}, "focus": "formula" }`。点击后会派发 action，同时把焦点移到当前插件界面中 key 匹配的输入框并全选内容。

### 通用字段

- `entry`：必填；页面是带进程交互的插件。
- `apiVersion`：当前必须为 `1`。
- `id` 不能以 `core.` 开头；`widgets` 与 `pages` 互斥。
- `themes` / `locales` 可选（见 [theme.md](theme.md)、[locale.md](locale.md)），可与 `pages` 共存；`mcpTools` 也可与页面共存（见 [README.md](README.md#插件级-mcp-工具)）。
- `shortcuts`：页面级键盘快捷键，声明在 `pages[]` 项中；命中后向该插件页派发对应 `action` / `args`。快捷键只在当前插件页激活时生效，并会拦截对应组合键，不再交给聚焦的输入框处理；按住键盘产生的重复事件不触发。示例：`mod+z`、`mod+y`、`mod+shift+z`。使用该字段须在清单与索引中声明相应的 `minAppVersion`。

## 2. 页面身份与导航

- 页面来源：`PageSource::Plugin { plugin_id, page_id }`。
- 当前页面：`AppState.page = Page::Plugin`，`active_plugin_page = Some((plugin_id, page_id))`。
- 宿主实例键：`PluginInstanceKey::Page("plugin_id:page_id")`。
- 顶栏页面下拉会列出所有已启用插件的页面；用户切换页面时宿主按 `pluginId + pageId` 调用插件。
- 每个页面只有**一个**页面实例（不像组件有 `instanceId` 多实例）；同一插件的多个页面通过 `pageId` 区分。

## 3. 协议

### render

首次打开页面、切回页面、`refreshSecs` 到点或 `action` 未返回 `ui` 时调用：

```json
{
  "method": "render",
  "pluginId": "git.projects",
  "pageId": "git",
  "state": {}
}
```

返回：

```json
{
  "ok": true,
  "ui": {
    "type": "row",
    "children": [
      { "type": "button", "label": "拉取", "action": "pull" },
      { "type": "button", "label": "推送", "action": "push" }
    ]
  },
  "topbar": {
    "type": "row",
    "gap": 4,
    "children": [
      { "type": "button", "label": "拉取", "action": "pull" },
      { "type": "button", "label": "推送", "action": "push" }
    ]
  },
  "menus": [
    {
      "key": "view",
      "title": "View",
      "items": [
        { "label": "重置分栏布局", "action": "resetSplit" }
      ]
    }
  ]
}
```

- `ui`：主内容区 UI 树。
- `topbar`：可选，必须是单行 `row` 节点；宿主渲染在应用顶栏页面入口左侧，并用竖线与右侧全局入口分隔。`render` 或带 `ui` 的 `action` 响应未带 `topbar` 时会清空旧工具栏；`action` 未返回 `ui` 时保留旧内容与旧工具栏，等待自动 render。
- `menus`：可选，最多 8 个菜单，详情见 [README.md](README.md#插件页顶栏菜单-menus)；仅当前插件页激活时显示在顶栏。`render` 或带 `ui` 的 `action` 响应未带 `menus` 时会清空旧菜单。
- `topbar` 内按钮使用与页面相同的 `action` 派发，失败 / 禁用行为与页面主体一致。

### action

用户在页面主体或顶栏点击交互控件时调用：

```json
{
  "method": "action",
  "pluginId": "git.projects",
  "pageId": "git",
  "action": "toggleInclude",
  "args": { "path": "src/main.rs" },
  "state": { "commitSummary": "fix" }
}
```

返回：

```json
{
  "ok": true,
  "toast": "已提交：fix",
  "ui": { "type": "col", "children": [] },
  "topbar": { "type": "row", "children": [] },
  "menus": []
}
```

- `ui` 可选；省略时宿主自动重新 render。
- `topbar` 可选；同时返回 `ui` 但未带 `topbar` 时会清空旧工具栏。
- `menus` 可选；同时返回 `ui` 但未带 `menus` 时会清空旧菜单。
- `state` 可选，只对宿主输入框状态做补丁（字符串写入、`null` 清空）。
- `messages`、`task` 与组件型插件一致（见 [README.md](README.md#消息与流式任务)）；MCP 工具调用见 [README.md](README.md#插件级-mcp-工具)。

### 输入与页面交互

- 页面内 `input` 的 `key` 独立保存在页面实例的输入状态表中；切换页面/重新 render 时保留用户已输入的内容，直到插件用 `state` 补丁或界面移除该输入框。
- 输入节点可设置 `submitAction`（回车提交）和 `changeAction` / `changeDelayMs`（防抖后台 action；后台执行不冻结页面）。
- 页面根布局通常设置 `{"type":"col","grow":true}`；`fill: true` 时宿主不提供外层滚动，需要滚动的内容自行加 `{"scroll": true}` 容器。
- `dialog`：页面内模态弹窗，由宿主提取为页面区域遮罩 + 居中卡片，不参与正文排版；支持标题栏关闭、遮罩点击、Esc（需 `dismissAction`）。正文照常渲染在遮罩后方。
- `select`：页面内下拉选择框，展开为宿主浮动菜单（`raise` 到最上层），支持选项徽标/图标/禁用，点击外部关闭；选中后合并节点 `args`、`value` 和选项 `args` 派发 `action`。
- `checkbox`：点击后宿主先乐观翻转视觉，插件成功返回 UI 后覆盖；失败回滚并显示操作错误。
- `topbar` / `menus` 内的按钮、下拉、分栏与复杂表单使用统一声明式节点：`button` / `select` 支持 `variant: "segment"`、`caption`、`growWeight`、`divider`、`iconOnly` 等；布局支持 `surface: "bar"`、`split` / `vdivider`，完整字段见 [README.md](README.md#声明式-ui-节点)。

## 4. 页面状态与行为

- 页面和组件共用 `WidgetRender` 状态：`ui` / `topbar` / `pending_action` / `action_error` / `error` / `refresh_secs` 等。
- 前台操作超过 0.35 秒后显示不参与排版的「正在处理操作」浮层；操作错误/刷新失败也以浮层提示显示在页面之上，不挤压内容布局。
- 页面正文的渲染状态由 `seq` 校验；过期请求结果不会覆盖新页面。
- 页面自动刷新按 `refreshSecs` 触发；刷新失败保留上次 UI 并显示错误。
- 页面 action 同样串行；失败时错误浮层可见，界面保留上次内容（若返回 `ui` 则更新）。
- 页面输入框防抖 action 与组件共用机制：后台执行，不显示 pending，也不会禁用页面按钮/输入。

## 5. 数据目录

宿主注入：

```text
APPDOCK_PLUGIN_DATA_DIR = %APPDATA%\AppDock\plugin-data\<pluginId>   # 开发版为 %APPDATA%\AppDockDev\plugin-data\<pluginId>
```

页面插件自己的配置、缓存和状态都写在该目录（或按需调用外部工具）；不要写进安装目录，因为安装目录可能在更新时被替换。

```text
%APPDATA%\AppDock\plugin-data\git.projects\
├─ config.json   # 插件自己的仓库列表等配置（示例）
└─ cache.json    # 插件自己的缓存（示例）
```

## 6. 超时与限制

- `render` 10 秒、`action` 30 秒、`task` 600 秒。
- 声明式 UI 限制（节点数 / 嵌套 / 文本长度 / stdout 大小等）见 [README.md](README.md#限制)，对页面与组件完全一致。
- `topbar` 必须是单个 `row` 节点；传其他节点类型会作为协议错误拒绝。
- 页面和组件不能混用形态；同一插件不能同时声明 `pages` 与 `widgets`。

## 7. 何时选择插件页而不是组件

适合做成**插件页**：

- 功能需要较大的操作区：列表 + 详情、分栏、表单、历史/差异查看等；
- 需要独立的顶栏操作入口（`topbar`）；
- 有多个子标签/面板（如变更、历史、分支）和较复杂的交互流程；
- 需要弹窗、下拉选择、分步确认等完整工作流。

适合做成**组件**（[widget.md](widget.md)）：

- 信息密度低、适合桌面卡片的小功能：笔记、计数器、媒体控制、状态总览；
- 需要用户在同一桌面放置多个实例（如多个笔记卡片）。

## 8. 示例

`EasyGame-Vac/appdock-plugins` 仓库 `plugins/git`（Git 项目，页面 id `git`）是当前完整的插件页示例：

- 单页 `fill: true` 左右分栏 + 内部滚动；
- 顶栏 `topbar` 与 `menus` 收纳仓库 / 分支 / 同步 / 视图命令；
- 仓库与分支使用 `select` 切换；文件列表 / 提交区 / 右侧 diff 之间使用可拖拽 `split` 分隔条；
- 添加仓库、移除确认使用 `dialog` 弹窗；
- 文件勾选使用 `checkbox` 乐观更新；
- 提交 / 分支 / 同步 / 历史等动作通过 `action` 响应刷新 UI；
- 插件数据保存在 `plugin-data/git.projects/`，旧数据迁移为兼容逻辑。

更多协议细节与全局安装/目录说明见 [README.md](README.md) 和 [../plugin-system.md](../plugin-system.md)。
