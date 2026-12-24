# AppDock 插件系统设计

> 说明：本文是早期 v1 协议设计记录，部分内容已过时，仅作为架构与历史设计参考。按插件形态整理的当前文档见 [plugins/README.md](plugins/README.md)（[组件型](plugins/widget.md) / [页面型·插件页](plugins/page.md) / [主题型](plugins/theme.md) / [语言包](plugins/locale.md)）。
> 状态：**历史设计记录**（v1 已实现并持续扩展：插件页顶栏 `topbar` / `menus`、`split`、插件级 `mcpTools`、主题与语言包纯数据插件、插件市场语言包等以 [plugins/README.md](plugins/README.md) 为准）。
> 适用范围：AppDock 桌面客户端（Rust + Rune）。

## 0. 实现状态（v1）

- 核心协议与清单校验：`crates/appdock-core/src/plugins.rs`
  - 发现 `%APPDATA%\AppDock\plugins\<id>` 与 `APPDOCK_PLUGIN_DIRS`
  - 校验 `plugin.json` / `apiVersion` / 图标白名单 / 组件尺寸与刷新间隔
  - 外部进程 stdin/stdout JSON 调用，`render` 10s / `action` 30s 超时并 kill
  - 声明式 UI 节点校验（最多 500 节点 / 12 层 / 单文本 4096 字符）
- 宿主状态机：`crates/appdock-ui/src/plugins.rs`
  - 启用/禁用持久化到 `%APPDATA%\AppDock\plugins.ini`
  - 后台 render / action、错误与悬空状态、动作后自动重渲染、按 `refreshSecs` 调度
- 控制台接入：
  - 新桌面项 `DeskItemKind::Plugin { plugin_id, widget_id }`，配置写入 `plugin=<id>:<w>:<h>:<plugin_id>:<widget_id>`
  - 通用渲染器 `crates/appdock-ui/src/components/console/widgets/plugin_widget.rs`
  - 「添加小部件」面板展示已启用插件的组件
  - 设置面板「插件」区域支持启用/禁用、重新加载、打开插件目录
- 示例插件：官方插件仓库 `EasyGame-Vac/appdock-plugins` 的 `plugins/demo`（计数器，演示 render/action/本地状态）与 `plugins/notes`（官方笔记插件 `notes.notes`）。
- 与上文设计的补充约定：
  - `action` 响应除 `toast` 外可以直接返回 `ui`，省去一次 `render`；省略 `ui` 时宿主自动重新 render
  - 组件声明支持 `minW/minH/defaultW/defaultH/refreshSecs` 网格与刷新字段
  - `button.args` 必须是 JSON 对象

## 0.1 GitHub 发现 / 安装（v1 已支持）

- **官方索引发现**：设置 → 插件 →「发现插件」，读取 `APPDOCK_PLUGIN_INDEX_URL`（默认 `https://raw.githubusercontent.com/EasyGame-Vac/appdock-plugins/main/index.json`，也支持本地文件路径 / `file://` 便于离线测试）。
  - 索引结构：`{ "plugins": [{ "id", "name", "description", "author", "repo", "ref"?, "subdir"?, "version"?, "icon"? }] }`
- **直接 GitHub 仓库安装**：设置 → 插件 →「GitHub 安装」，支持 `owner/repo`、`owner/repo@ref`、`https://github.com/owner/repo`、`https://github.com/owner/repo/tree/<ref>/<subdir>`。
  - 先读取 `raw.githubusercontent.com/<owner>/<repo>/<ref|HEAD>/<subdir>/plugin.json` 并校验，展示名称/版本/作者/入口命令/组件预览
  - 用户确认后下载仓库 zip 并安装到 `%APPDATA%\AppDock\plugins\<id>`；同名插件已存在时先备份旧目录再安全替换（更新/重装）
  - 网络请求使用系统 `curl.exe`，解压用 `tar.exe`（失败回退 PowerShell `Expand-Archive`），不引入额外 HTTP/ZIP 依赖
- **来源记录**：`%APPDATA%\AppDock\plugin-sources.json` 记录 GitHub 来源（repo / ref / subdir / 已安装版本），设置里显示来源并可「检查更新」：发现新版本时打开更新预览确认后覆盖安装
- **卸载**：仅允许卸载受管插件目录 `%APPDATA%\AppDock\plugins` 下的插件，设置里「卸载」需二次确认
- **安全**：只接受 https/本地索引，安装前强制展示 `plugin.json` 预览与入口命令，不会自动静默安装或静默更新

## 1. 目标

让 AppDock 在不修改、不重新编译核心代码的前提下，通过外部插件包扩展界面与功能能力，并由 AppDock 统一管理插件的生命周期、运行状态和错误反馈。

典型场景：

- 把「本地项目 devctl」做成插件，而不是写死在 `WidgetKind` 里；
- 以后可以增加更多控制台组件（待办、音乐源、监控面板等）；
- 第三方或用户自己写的 Node / Python / exe 工具都能接入 AppDock。

## 2. 什么是 AppDock 插件系统

### 2.1 定义

插件系统由三部分组成：

1. **插件包与清单（Manifest）**：每个插件是独立目录/压缩包，包含 `plugin.json` 和实现文件。
2. **稳定契约（Protocol / API）**：AppDock 与插件之间固定的通信协议和声明式 UI 规则。
3. **宿主生命周期管理（Host）**：发现、校验、启用/禁用、调用、超时、错误展示、状态持久化。

核心原则：

- **核心不关心插件用什么语言实现**，只认清单和协议；
- **新增功能不需要改 AppDock 源码，也不需要重新构建**；
- **插件提供数据、声明式界面和动作，AppDock 用原生 Rune 组件渲染**，保证视觉和主题统一；
- **失败必须可见**：插件缺失、被禁用、超时、非法输出都要明确显示原因，不能静默跳过。

### 2.2 什么不是插件系统

- 在 Rust 源码里增加几个 `match` 分支的内置组件（当前 `WidgetKind` 模式）；
- 插件直接注入任意 HTML / CSS / JavaScript；
- 只支持某一种固定形态（例如只支持固定字段的项目列表），无法扩展；
- 未经用户确认自动从网络安装并执行任意代码。

## 3. 插件边界（第一版）

第一版只开放**控制台组件**和**组件动作**两个扩展点，其他核心能力暂不开放，避免协议一开始铺得过大。

### 3.1 插件可以提供

- 一个或多个控制台组件（Widget）
- 组件内的按钮/动作（Action）
- 组件自行声明的刷新间隔
- 组件在宿主中的简单反馈（Toast）

### 3.2 暂不开放

- 软件扫描来源、winget 更新/卸载逻辑
- 主题、字体、全局样式
- 任意原生窗口、系统级注册表操作
- 插件自定义 Rust 原生 UI 代码

后续可按需扩展：快速命令入口、软件扫描/封面/更新 provider、主题 provider、常驻事件流等。

## 4. 插件目录与清单

### 4.1 目录约定

```text
%APPDATA%\AppDock\plugins\<plugin-id>\
  plugin.json
  main.js / main.py / plugin.exe / ...
```

开发期可支持额外插件搜索目录（环境变量或设置项，例如 `APPDOCK_PLUGIN_DIRS`）。

### 4.2 `plugin.json` 示例

```json
{
  "id": "devctl",
  "name": "本地项目",
  "version": "1.0.0",
  "description": "devctl 本地项目启动、停止与日志",
  "author": "EasyGame-Vac",
  "apiVersion": 1,
  "entry": ["node", "main.js"],
  "widgets": [
    {
      "id": "projects",
      "title": "本地项目",
      "description": "启动、停止、重启本地项目，查看端口与日志",
      "icon": "terminal",
      "minHeight": 392,
      "refreshSecs": 6
    }
  ]
}
```

### 4.3 清单字段

| 字段 | 说明 |
| --- | --- |
| `id` | 插件唯一标识，只允许字母数字、点、下划线、中划线 |
| `name` / `version` / `description` / `author` | 展示信息 |
| `apiVersion` | 协议版本，不兼容时拒绝加载并显示明确错误 |
| `entry` | 启动插件的命令数组，例如 `["node", "main.js"]` |
| `widgets` | 插件声明的控制台组件列表 |
| `widgets[].id` | 组件在插件内唯一 |
| `widgets[].title` / `description` | 控制台组件标题与「添加组件」说明 |
| `widgets[].icon` | 仅允许内置图标名白名单 |
| `widgets[].minHeight` | 建议卡片最小高度 |
| `widgets[].refreshSecs` | 自动 render 刷新间隔（可选，0 或省略表示仅手动/动作后刷新） |

## 5. 宿主与插件职责划分

### 5.1 AppDock 宿主负责

- 扫描插件目录，解析和校验 `plugin.json`
- 维护插件状态：启用/禁用/重载、错误信息、版本检查
- 后台线程调用插件，处理超时、进程终止、stderr 收集
- 解析插件返回的 JSON，校验协议和 UI 节点上限
- 把声明式 UI 渲染为 Rune 原生组件（卡片外壳、主题、图标、Toast）
- 保存插件启停状态与控制台组件实例配置
- 提供插件管理界面
- 插件被移除/禁用后，已保存的组件显示“插件未启用/未安装”错误卡片

### 5.2 插件负责

- 实现自己的业务逻辑（如调用 devctl CLI）
- 按协议处理 `render` / `action` 请求
- 返回合法 JSON；失败时返回 `{ "ok": false, "error": "..." }`
- 不依赖 AppDock 内部私有路径；工作目录由宿主设为插件目录

## 6. 通信协议 v1（外部进程 + JSON）

第一版采用**一次性短进程**：每次请求启动一次插件进程，stdin 传入 JSON，stdout 返回 JSON，进程退出。避免管理常驻进程的复杂性，兼容 Node / Python / exe / cmd。

### 6.1 调用方式

宿主执行清单中的 `entry`，并把请求 JSON 写入插件 stdin；插件只向 stdout 输出一份 JSON，诊断信息写 stderr。

超时建议：

- `render`：10 秒
- `action`：30 秒（启动项目/跑命令可能较慢）
- 超时由宿主 kill 进程并返回明确错误

### 6.2 请求与响应

#### render

请求：

```json
{
  "method": "render",
  "pluginId": "devctl",
  "widgetId": "projects",
  "instanceId": "w-12",
  "state": {}
}
```

成功响应：

```json
{
  "ok": true,
  "ui": {
    "type": "col",
    "gap": 8,
    "children": [
      {
        "type": "row",
        "gap": 8,
        "children": [
          { "type": "text", "text": "game", "tone": "default", "grow": true },
          { "type": "badge", "text": "在线", "tone": "ok" }
        ]
      },
      {
        "type": "button",
        "key": "stop-game",
        "label": "停止",
        "tone": "danger",
        "action": "stop",
        "args": { "name": "game" }
      }
    ]
  }
}
```

#### action

请求：

```json
{
  "method": "action",
  "pluginId": "devctl",
  "widgetId": "projects",
  "instanceId": "w-12",
  "action": "stop",
  "args": { "name": "game" },
  "state": {}
}
```

成功响应：

```json
{
  "ok": true,
  "toast": "已停止 game"
}
```

宿主收到成功响应后弹出 Toast（如有），并重新调用该组件的 `render` 刷新。

#### 失败响应

```json
{
  "ok": false,
  "error": "端口 8765 已被占用"
}
```

宿主必须在组件内或 Toast 中展示原始错误原因；进程非零退出、超时、非法 JSON、缺少必要字段同样视为失败并暴露。

### 6.3 状态与持久化

- 插件启停状态存储在 `%APPDATA%\AppDock\plugins.ini`（或 `plugins.json`）。
- 组件实例配置仍保存在 `console.ini`。
- 插件自身如需保存数据，写入自己的插件目录或 `%APPDATA%\AppDock\plugin-data\<plugin-id>\`。
- 是否给插件提供可写的 `state` 取决于后续需求；第一版插件状态由插件自己管理文件，宿主只传 `instanceId` / `state` 空对象作为扩展点。

## 7. 声明式 UI 节点（v1）

由 AppDock 统一渲染，插件只描述结构与语义样式，不注入 CSS/HTML。

### 7.1 节点类型

| 类型 | 用途 | 主要字段 |
| --- | --- | --- |
| `col` | 纵向布局 | `gap`, `children`, `align`, `wrap` |
| `row` | 横向布局 | `gap`, `children`, `align`, `wrap` |
| `spacer` | 弹性占位 | — |
| `divider` | 分隔线 | — |
| `text` | 文本 | `text`, `tone`, `font`(`body`/`small`/`micro`/`title`), `grow`, `maxLines`, `truncate` |
| `badge` | 状态胶囊 | `text`, `tone`, `dot` |
| `icon` | 内置图标 | `name`（白名单）, `size`, `tone` |
| `progress` | 进度条 | `value`(0..1), `tone` |
| `button` | 可点击动作 | `key`, `label`, `icon`, `tone`, `disabled`, `action`, `args`, `grow` |

### 7.2 tone 语义色

`default` / `muted` / `ok` / `warn` / `danger` / `accent`

由 AppDock 的浅色/深色主题映射到实际颜色，插件不提供颜色值。

### 7.3 限制与校验

- 最大节点数量、最大嵌套深度、字符串长度都设上限（例如 500 节点 / 12 层 / 单文本 4KB）
- 超过限制直接返回明确错误，不渲染半截
- 未知节点类型、未知 icon 名视为插件协议错误并显示在组件内

### 7.4 后续可扩节点

- 输入框、多行文本、勾选框、下拉框
- 列表/表格/滚动容器
- 图片/图表
- 表单状态回传（`state` 双向绑定）

## 8. AppDock 代码接入点

### 8.1 控制台组件模型

当前：

```rust
pub struct WidgetInstance {
    pub id: u64,
    pub kind: WidgetKind, // 编译期枚举
}
```

目标：

```rust
pub struct WidgetInstance {
    pub id: u64,
    pub source: WidgetSource,
}

pub enum WidgetSource {
    Builtin(WidgetKind),
    Plugin { plugin_id: String, widget_id: String },
}
```

`console.ini` 保持向后兼容：

```ini
# 现有内置组件
widget=1:quick_apps
# 插件组件
widget=12:plugin:devctl:projects
```

加载规则：

- 旧的 `widget=1:quick_apps` 继续解析为 `Builtin`
- 插件不存在/被禁用时保留实例，渲染错误占位卡片并提供移除按钮
- `next_widget_id` 仍按数字 id 递增

### 8.2 新增插件宿主模块

建议新增 `crates/appdock-core/src/plugins.rs`（或独立 crate `appdock-plugins`）：

- 发现插件目录、解析/校验 manifest
- 解析入口命令（Node / Python / exe / cmd）
- 后台线程执行请求，超时 kill，收集 stdout/stderr
- 返回强类型结果给 UI 层
- 单元测试：manifest 校验、非法 JSON、超时、未知 action

UI 层新增 `PluginState`（或类似 `DevctlState` 的异步状态机）：

- `plugins: Vec<PluginInfo>`（启用状态、路径、错误）
- 每个插件 widget 实例的 `pending action`、`last_error`、`render_ui`
- channel + Rune Waker 唤醒机制，沿用 `devctl.rs` 的模式
- 统一在 `poll` 中驱动，按 `refreshSecs` 调度 `tx.wake_after`

### 8.3 通用插件组件渲染器

在 `components/console/widgets/` 新增 `plugin_widget.rs`：

- 根据 `WidgetInstance` 的 `Plugin` source 调用宿主获取 UI 树
- 使用现有主题 token 渲染 `col/row/text/badge/button/...`
- 按钮点击触发 action，期间禁用控件并显示进行中状态
- 插件错误、加载中、无输出、插件缺失都有明确视觉状态

### 8.4 插件管理界面

在设置面板或独立页增加「插件」区域：

- 列出插件：名称、版本、描述、作者、路径、启用状态
- 启用/禁用开关
- 重新加载 / 打开插件目录
- 从文件夹导入安装（第一版可先只支持放入插件目录 + 刷新）
- 展示加载错误、协议错误、最近一次调用错误
- 卸载前确认，且不删除插件数据目录（除非明确确认）

## 9. 第一个落地示例：devctl 插件化

把现有「本地项目」从 Rust 内置组件迁成插件，验证完整闭环：

- `plugin.json` 声明 `devctl` 插件和 `projects` 组件
- 插件脚本负责调用 `devctl list --json` / `start` / `stop` / `restart` / `logs`
- `render` 返回项目列表，每行包含名称、状态、端口、运行时间与启动/停止/重启/打开/日志按钮
- 点击按钮走 `action`，返回 Toast 并刷新
- 日志可以使用插件内声明式 UI 展示，或后续扩展弹窗/详情协议

这样可以验证：

- 清单发现与控制台添加
- 外部进程 render / action
- 超时与错误展示
- 持久化组件实例
- 真实本地工具接入

## 10. 安全与信任边界

- 外部进程插件本质上是**本地受信任代码**，拥有当前用户权限，可执行任意命令。
- 第一版不做强沙箱，但必须：
  - 安装/启用时明确提示插件来源与风险
  - 不自动从网络下载并执行插件
  - 宿主限制超时、输出大小、UI 节点数量
  - 插件权限问题（如文件系统、网络）先在 UI 中说明，不假装有沙箱
- 若未来需要隔离第三方插件，再评估 WASM 运行时（如 wasmtime/wasmi）或受限子进程沙箱；这会显著增加体积与开发成本，不建议第一版引入。

## 11. 实施路线

### 阶段 1：插件核心

- 插件目录扫描、`plugin.json` 解析校验、启用状态持久化
- 外部进程调用器（stdin/stdout JSON、超时、kill、错误收集）
- 单元测试与 fixture 插件

### 阶段 2：声明式 UI 与组件接入

- 声明式 UI 节点校验与通用 Rune 渲染器
- `WidgetSource::Plugin`、`console.ini` 兼容解析
- 添加组件选择器纳入插件组件
- render / action 刷新与 pending 状态

### 阶段 3：管理界面与体验

- 设置中的插件管理列表：启用/禁用/重载/打开目录/错误展示
- 插件缺失/禁用错误卡片
- 从文件夹安装（可选压缩包导入）
- 日志/诊断信息（最近错误、stderr 摘要）

### 阶段 4：devctl 首个官方插件

- 将当前内置「本地项目」迁移为插件实现
- 用真实 devctl 和 mock 插件完成端到端验证
- 形成 `docs/plugin-api.md`（面向插件作者的最小协议文档）

### 后续可扩展

- 常驻插件进程与事件推送（stdio JSON-RPC / 长连接）
- 输入控件与表单双向状态
- 快速命令/命令面板扩展
- 软件扫描、封面、更新检查 provider
- WASM 沙箱、插件市场/仓库

## 12. 待确认问题

1. 第一版插件 UI 是否采用上面的声明式原生节点，还是先只支持少数固定模板（成本更低但扩展性弱）？
2. 内置的常用软件 / 常用功能 / 笔记 / 音乐是否保持内置，只让新功能以插件形式接入？
3. 插件安装第一版做到“放入插件目录 + 自动发现”，还是需要做文件夹/zip 导入向导？
4. 是否为插件提供统一的持久化数据目录 `plugin-data/<id>/`，还是由插件自行写自己的目录？
5. 是否需要第一版就支持常驻插件进程/事件推送，还是先一次性调用足够？
