# 组件型插件（Widget）

组件型插件（小组件插件）以卡片形式放在 AppDock **控制台桌面网格**中，例如笔记、演示计数器和本地项目。一个组件插件可以有多个实例，每个实例独立渲染和保存状态。

> 与插件页的区别：组件是桌面网格卡片；整页主内容区的插件见 [page.md](page.md)。

## 1. 清单（`plugin.json`）

在 `plugin.json` 中声明 `widgets` 数组；不能同时声明 `pages`（同一插件只能选择一种 UI 形态）。

```json
{
  "id": "notes.notes",
  "name": "笔记",
  "version": "1.0.0",
  "description": "多行随手记，按实例独立保存",
  "author": "AppDock",
  "apiVersion": 1,
  "entry": ["node", "main.mjs"],
  "widgets": [
    {
      "id": "notes",
      "title": "笔记",
      "description": "多行随手记，自动保存到本机",
      "icon": "note",
      "minW": 2,
      "minH": 2,
      "defaultW": 3,
      "defaultH": 2,
      "refreshSecs": 0
    }
  ]
}
```

字段说明：

| 字段 | 必填 | 默认值 | 约束 |
| --- | --- | --- | --- |
| `id` | 是 | — | 插件内唯一合法 id（字母数字、`.`、`_`、`-`） |
| `title` | 是 | — | 非空显示标题 |
| `description` | 否 | `""` | 控制台「添加小部件」说明 |
| `icon` | 否 | `sparkle` | 必须在内置图标白名单内 |
| `minW` / `minH` | 否 | `2` / `2` | 宽 1..=8，高 1..=6 格 |
| `defaultW` / `defaultH` | 否 | `max(minW,4)` / `max(minH,2)` | 必须在最小尺寸到最大尺寸之间 |
| `refreshSecs` | 否 | `0` | 自动刷新间隔，0 表示不自动刷新（范围 0..=3600 秒） |

### 通用字段

- `entry`：必填，例如 `["node", "main.mjs"]`、`["python", "main.py"]` 或可执行文件。
- `apiVersion`：当前必须为 `1`。
- `id` 不能以保留前缀 `core.` 开头。
- `themes` / `locales` 可选（见 [theme.md](theme.md)、[locale.md](locale.md)）；与 `widgets` 可共存，但 `widgets` 与 `pages` 互斥。
- `mcpTools` 可选：组件插件也可以声明插件级 MCP 工具（例如笔记组件把笔记读写暴露给 AI，见 [README.md](README.md#插件级-mcp-工具)）。

## 2. 实例与配置

每个组件实例是控制台桌面上的一个独立卡片：

```rust
DeskItemKind::Plugin { plugin_id, widget_id }
```

- 同一插件可以有多个实例（例如放两个笔记卡片）。
- `console.ini` 中保存为：

```text
plugin=<item_id>:<w>:<h>:<plugin_id>:<widget_id>
```

- 向插件请求时，实例标识为：

```text
instanceId = "w-<item_id>"
```

插件应使用 `instanceId` 隔离每个实例的数据（笔记插件保存为 `notes/w-3.txt` 这样的文件）。

## 3. 协议

### render

首次出现、自动刷新到点或 `action` 未返回 `ui` 时，宿主调用：

```json
{
  "method": "render",
  "pluginId": "notes.notes",
  "widgetId": "notes",
  "instanceId": "w-3",
  "state": { "text": "" }
}
```

返回：

```json
{
  "ok": true,
  "ui": {
    "type": "col",
    "children": [
      { "type": "input", "key": "text", "multiline": true, "grow": true },
      { "type": "text", "text": "自动保存到本机", "size": "micro", "tone": "muted" }
    ]
  }
}
```

`ui` 必须是合法的声明式 UI 树；节点见本目录 [README.md](README.md#声明式-ui-节点)。

### action

用户点击按钮 / 勾选框 / 输入提交，或输入框防抖触发时，宿主调用：

```json
{
  "method": "action",
  "pluginId": "notes.notes",
  "widgetId": "notes",
  "instanceId": "w-3",
  "action": "save",
  "args": {},
  "state": { "text": "当前内容" }
}
```

返回可以是：

```json
{ "ok": true, "toast": "已保存", "ui": { "type": "col", "children": [] } }
```

- `toast` 可选，会在右下角弹出全局 Toast；
- `ui` 可选，省略时宿主会自动再发一次 `render`；
- `state` 可选，用于清空/修正宿主输入框状态：

```json
{ "ok": true, "state": { "text": "" } }
```

- `messages` / `task` 与页面型插件相同，可上报活动中心消息或启动流式任务（见 [README.md](README.md#消息与流式任务)）。

### 输入防抖自动保存

输入节点可声明：

```json
{
  "type": "input",
  "key": "text",
  "multiline": true,
  "changeAction": "save",
  "changeDelayMs": 600,
  "grow": true,
  "markdown": true
}
```

含义：

- 用户停止输入 600ms 后，宿主自动以**后台 action** 调用 `action: "save"`，请求中携带最新 `state.text`；
- 后台 action 不显示「正在处理」、不禁用输入和按钮，不会打断继续输入；
- 同一输入框继续输入会重置计时；前一个保存还没结束时会等待后再保存最新内容；
- 应用退出前，宿主会同步执行尚未触发的防抖保存，避免丢字。

笔记插件就是通过该机制实现自动保存，同时保留了一个手动「保存」按钮作为兜底。

### task

在组件中启动流式任务：

```json
{
  "ok": true,
  "task": {
    "title": "导出计数报告",
    "subtitle": "可选说明",
    "action": "export-run",
    "args": {},
    "cancelable": true
  }
}
```

宿主随后启动 `method: "task"` 的插件进程，请求包含 `widgetId`、`instanceId`、`taskId`、`action`、`args`、`state`，插件逐行输出 NDJSON 事件（`progress` / `log` / `done` / `error`）。详见 [README.md](README.md#消息与流式任务) 和 appdock-plugins 仓库 `plugins/demo`。

## 4. 渲染与交互行为

- 组件卡片标题栏使用清单里的 `title` 和 `icon`；正文由插件返回的 `ui` 渲染。
- 前台 action 执行期间，组件顶部显示「正在处理操作」条；**后台输入防抖 action 不显示此条**，输入框保持可编辑。
- action 失败会在组件内显示错误条；刷新失败也会显示错误条并保留上次界面，错误原因可见。
- `refreshSecs = 0` 时不自动轮询；动作完成后仍会按返回的 `ui` 或自动 render 刷新。
- 多行 `input` 且 `grow: true` 时会占用剩余高度（适合笔记类组件）；组件内容区本身可滚动。
- 多行 `input` 且 `markdown: true` 时启用编辑态 Markdown 结构识别（标题、代码块 blocks 与行内 marks），未声明时保持普通纯文本输入。
- `text.markdown` 预览支持独立图片（远程图片异步加载，本地图片相对于插件数据目录解析）、脚注引用/脚注区与常见 HTML 子集；`script`、`style` 与 HTML 注释不会渲染。
- 复选框点击会先**乐观翻转**视觉状态，插件返回权威 UI 后覆盖；失败回滚并显示错误。
- 组件不能使用页面 `topbar` 字段（会被忽略）；`dialog` 在组件中不提供宿主页面级浮层，会降级为普通面板渲染，建议组件内用普通布局表达。

## 5. 数据目录

宿主以环境变量传入：

```text
APPDOCK_PLUGIN_DATA_DIR = %APPDATA%\AppDock\plugin-data\<pluginId>   # 开发版为 %APPDATA%\AppDockDev\plugin-data\<pluginId>
```

该目录与插件安装目录分离，插件更新/卸载后仍保留。示例（笔记插件）：

```text
%APPDATA%\AppDock\plugin-data\notes.notes\notes\w-3.txt
```

插件也可以读取旧版本遗留文件做迁移（笔记插件首次打开会导入 `%APPDATA%\AppDock\note-<id>.txt`，不删除旧文件）。

## 6. 刷新与超时

- `render` 超时 10 秒；`action` 超时 30 秒；`task` 超时 600 秒。
- 超时、非零退出、非法 JSON、非法 UI 节点都会作为错误展示，不会静默忽略。
- 同一实例同一时间只执行一个 action；旧请求响应会按序号丢弃。

## 7. 示例与本地调试

- appdock-plugins 仓库 `plugins/demo`：计数、按钮、Toast、活动中心消息、流式任务。
- appdock-plugins 仓库 `plugins/notes`：多行输入、`changeAction` 防抖自动保存、实例隔离、旧数据迁移，并通过 `mcpTools` 提供 `list_notes` / `create_note` / `write_note`；默认由 `preinstall-plugins.json` 预安装并出现在默认桌面，「添加小部件」中也可添加新实例。
- 本地调试：插件管理 →「添加插件」输入本地插件目录并扫描，确认添加后复制到受管插件目录；开发中也可设置 `APPDOCK_PLUGIN_DIRS` 直接引用开发目录，修改 `main.mjs` 后点「重新加载」生效。
