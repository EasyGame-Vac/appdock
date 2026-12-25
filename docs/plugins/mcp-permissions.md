# AppDock MCP 工具权限说明

> 来源：`crates/appdock-ui/src/ai.rs` 的 `ToolPermission`、`McpPermissionMode`、`MCP_TOOL_PERMISSIONS`，以及 `crates/appdock-ui/src/lib.rs` 的 `ai_tool_effective_permission` / `poll_ai`。
> 本文档用于记录「哪些 MCP 工具可直接执行、哪些需要用户确认、用户如何选择权限」的口径与实现状态。

## 三层模型

1. **工具默认档位**（固有属性，见 `MCP_TOOL_PERMISSIONS`）
2. **用户全局策略**（设置页单选 `mcp_permission_mode`）：询问 / 谨慎 / 全权负责
3. **按工具覆盖**（设置页每行开关，`mcp_tool_override_<name> = direct | confirm`），优先于前两层

`生效权限 = 覆盖值 ?? 默认档位在全局策略下是否需确认`；只读工具永远直接执行（覆盖不能把它改成需确认）。

## 工具默认档位

| 档位 | 含义 | 面板标签 |
| --- | --- | --- |
| `ReadOnly` | 只读取信息，不改变 AppDock 或系统状态；任何模式下都直接执行 | 只读（灰） |
| `DirectLow` | 低风险直接操作（启动/打开/加组件/壁纸/重载插件等），可撤销或无破坏 | 直接执行（绿） |
| `DirectHigh` | 高风险直接操作（移除/解散/重命名/重排等批量或破坏性但仍可撤销） | 谨慎执行 |
| `Confirm` | 默认需要用户确认（计划类、安装/卸载/更新/结束运行等） | 需要确认（黄） |

- 未知工具名默认按 `Confirm`（最保守）处理。
- 插件通过 `mcpTools` 声明的工具：`readOnly: true` → `ReadOnly`；否则 → `DirectLow`。
  （插件工具的 `destructive` 提示仅用于 MCP 协议标注，不改变权限档位。）
- `apply_console_order` 默认只读（预览）；`dry_run=false` 时按 `DirectHigh` 处理。

## 用户全局策略（设置 → AI 接入 → MCP 权限策略）

| 策略 | `mcp_permission_mode` | 直接执行 | 需要确认 |
| --- | --- | --- | --- |
| 询问（默认） | `ask` | `ReadOnly`、`DirectLow` | `DirectHigh`、`Confirm` |
| 谨慎 | `cautious` | `ReadOnly`、`DirectLow`（也可通过覆盖放行单个工具） | `DirectHigh`、`Confirm` |
| 全权负责 | `full` | 全部（含 `DirectHigh`、`Confirm`、`plan_*`、`confirm_plan`） | 无 |

说明：
- 谨慎档保留 `DirectLow` 直接执行是为了不打断日常操作；如需连低风险也确认，可对单个工具点覆盖为「需要确认」。
- 全权负责下 `plan_*` 与 `confirm_plan` 不再弹窗，直接执行并记录「全权负责：自动执行 AI 计划」到活动中心，仍可按轮次撤销；也支持「先生成计划再 `confirm_plan`」的流程（`confirm_plan` 返回 `status: executed`）。

## 按工具覆盖

- 设置页「MCP 工具权限总览」每行右侧按钮：
  - 当前生效为「直接执行」→ 按钮「改为需确认」（写入 `direct`→`confirm`）；
  - 当前生效为「需要确认」→ 按钮「改为直接执行」（写入 `confirm`→`direct`）；
  - 已覆盖 → 按钮「恢复默认」（删除该覆盖，跟随全局策略）。
- 只读工具不显示覆盖按钮（始终直接执行）。
- 覆盖值持久化在 `settings.ini` 的 `mcp_tool_override_<工具名>=direct|confirm`，未知值被忽略。

## 运行时行为（按 `ai_tool_effective_permission` 判定）

- 生效为「直接执行」：工具直接执行（返回 `{ ok: true, ... }`）。
- 生效为「需要确认」且全局策略不是 `full`：直接调用（如 `plan_updates`、`confirm_plan` 等）返回明确错误，提示改用对应 `plan_*` 流程或在设置里调整；`plan_*` 仍然生成计划并返回 `awaiting_confirmation`，`confirm_plan` 只弹原生确认窗（`pending_confirmation`），不代用户确认。
- 全权负责（`full`）：需要确认的工具自动确认执行；`plan_*` 返回 `status: executed`；`confirm_plan` 直接执行计划并返回 `status: executed`。
- 同一时间只允许一个待确认计划（`ai_confirm`）的限制只在「需要确认」路径生效；全权模式不占用该状态。

## 完整工具清单（默认档位）

### 只读（ReadOnly）

| 工具 | 说明 |
| --- | --- |
| `overview` | 读取扫描状态、软件数量与最近错误 |
| `list_apps` | 查询已安装软件 |
| `get_app` | 读取单个软件信息 |
| `list_updates` | 读取可用更新 |
| `list_recent_errors` | 读取活动中心错误 |
| `get_console_layout` | 读取控制台桌面布局 |
| `list_widgets` | 列出可添加的小组件 |
| `list_plugins` | 列出已安装插件 |
| `get_plugin` | 读取单个插件信息 |
| `scan_plugin_source` | 扫描本地/GitHub 插件但不安装 |
| `apply_console_order`（`dry_run=true`，默认） | 预览桌面排序（不改变状态） |

### 低风险直接执行（DirectLow）

| 工具 | 说明 |
| --- | --- |
| `launch_app` | 启动指定软件 |
| `open_app_detail` | 打开软件详情弹窗 |
| `open_app_folder` | 在资源管理器中打开安装目录 |
| `scan_apps` | 触发重新扫描本机软件 |
| `check_updates` | 触发检查软件更新 |
| `set_dock_pin` | 把软件移到 Dock 或移出 |
| `add_app_to_desktop` | 把软件放到控制台桌面 |
| `add_widget` | 直接把组件加到控制台桌面（可撤销，不需要确认） |
| `set_wallpaper` | 设置控制台背景 |
| `open_plugin_folder` | 在资源管理器中打开插件目录 |
| `reload_plugins` | 重新扫描并加载插件 |
| `set_plugin_enabled` | 切换插件启用状态 |

### 高风险直接执行（DirectHigh，询问/谨慎档下需要确认）

| 工具 | 说明 |
| --- | --- |
| `remove_app_from_desktop` | 从桌面移除软件（可撤销） |
| `remove_widget` | 从桌面移除组件（可撤销） |
| `rename_folder` | 重命名桌面文件夹 |
| `dissolve_folder` | 解散桌面文件夹（可撤销） |
| `apply_console_order`（`dry_run=false`） | 按顺序整理桌面 |

### 需要确认（Confirm）

| 工具 | 说明 |
| --- | --- |
| `plan_add_widget` | 旧接口：生成添加组件的确认计划；请改用 `add_widget` |
| `plan_merge_apps_to_folder` | 生成合并文件夹计划并确认 |
| `plan_install_plugin` | 生成安装插件计划并确认 |
| `plan_update_plugin` | 生成更新插件计划并确认 |
| `plan_uninstall_plugin` | 生成卸载插件计划并确认 |
| `plan_updates` | 生成软件更新计划并确认 |
| `plan_uninstall_app` | 生成软件卸载计划并确认 |
| `plan_stop_app` | 生成结束运行计划并确认 |
| `confirm_plan` | 把计划交给用户在 AppDock 原生确认框确认 |

## 权限总览入口（设置页）

- 位置：**设置 → AI 接入（OpenCode）** 区块内。
  - 上方「MCP 权限策略」：三个按钮（询问（默认）/ 谨慎 / 全权负责）+ 当前策略说明。
  - 下方「MCP 工具权限总览」：列出内置工具 + 已启用插件的 `mcpTools`；每行显示名称、当前生效结果（直接执行/需要确认）、默认档位与说明，非只读行有覆盖按钮。
- 数据来源：`crates/appdock-ui/src/ai.rs` 的 `tool_permission_overview(mode, overrides)`。

## 持久化

`settings.ini`：
- `mcp_permission_mode=ask|cautious|full`（缺省 `ask`）
- `mcp_tool_override_<工具名>=direct|confirm`（仅非默认值）

## 尚未做 / 后续

- 全权负责的「全权」目前作用于内置工具与插件 `mcpTools` 的统一判定；插件内部对自身工具可能有额外约束（由插件自行决定）。
- 未做按插件整组开关（目前按工具覆盖，插件工具名带 `appdock_plugin_<plugin>_` 前缀，可逐项覆盖）。
- 内置助手（小坞 ACP）的权限选项与 MCP 权限策略是两套独立机制。

## 工具清单

### 只读（ReadOnly）

| 工具 | 说明 |
| --- | --- |
| `overview` | 读取扫描状态、软件数量与最近错误 |
| `list_apps` | 查询已安装软件 |
| `get_app` | 读取单个软件信息 |
| `list_updates` | 读取可用更新 |
| `list_recent_errors` | 读取活动中心错误 |
| `get_console_layout` | 读取控制台桌面布局 |
| `list_widgets` | 列出可添加的小组件 |
| `list_plugins` | 列出已安装插件 |
| `get_plugin` | 读取单个插件信息 |
| `scan_plugin_source` | 扫描本地/GitHub 插件但不安装 |

### 直接执行（Direct）

| 工具 | 说明 |
| --- | --- |
| `launch_app` | 启动指定软件 |
| `open_app_detail` | 打开软件详情弹窗 |
| `open_app_folder` | 在资源管理器中打开安装目录 |
| `scan_apps` | 触发重新扫描本机软件 |
| `check_updates` | 触发检查软件更新 |
| `set_dock_pin` | 把软件移到 Dock 或移出 |
| `add_app_to_desktop` | 把软件放到控制台桌面 |
| `remove_app_from_desktop` | 从桌面移除软件（可撤销） |
| `add_widget` | **直接把组件加到控制台桌面**（可撤销，不需要确认） |
| `remove_widget` | 从桌面移除组件（可撤销） |
| `rename_folder` | 重命名桌面文件夹 |
| `dissolve_folder` | 解散桌面文件夹（可撤销） |
| `set_wallpaper` | 设置控制台背景 |
| `apply_console_order` | `dry_run=false` 时按顺序整理桌面 |
| `open_plugin_folder` | 在资源管理器中打开插件目录 |
| `reload_plugins` | 重新扫描并加载插件 |
| `set_plugin_enabled` | 切换插件启用状态 |

### 需要确认（Confirm）

| 工具 | 说明 |
| --- | --- |
| `plan_add_widget` | 旧接口：生成添加组件的确认计划；请改用 `add_widget` |
| `plan_merge_apps_to_folder` | 生成合并文件夹计划并确认 |
| `plan_install_plugin` | 生成安装插件计划并确认 |
| `plan_update_plugin` | 生成更新插件计划并确认 |
| `plan_uninstall_plugin` | 生成卸载插件计划并确认 |
| `plan_updates` | 生成软件更新计划并确认 |
| `plan_uninstall_app` | 生成软件卸载计划并确认 |
| `plan_stop_app` | 生成结束运行计划并确认 |
| `confirm_plan` | 把计划交给用户在 AppDock 原生确认框确认 |

## 行为说明

- **`add_widget`**：调用即直接添加组件（`ai_apply_add_widget`：写 `console.ini`、设置撤销条、记录活动中心），不进入 `ai_plan` / 确认流程；重复调用会新增多个实例。
- **`plan_*` + `confirm_plan`**：生成计划后状态为 `awaiting_confirmation`，`confirm_plan` 只负责打开原生确认弹窗并返回 `pending_confirmation`，**不会**代用户确认；同一时间只允许一个待确认计划（否则返回「已有待确认的 AI 请求」）。
- **`apply_console_order`**：`dry_run=true`（默认）只显示预览；`dry_run=false` 走计划确认。
- **插件 MCP 工具**：按插件声明的 `mcpTools` 直接路由到插件进程；只读工具不触发组件刷新，非只读工具调用后会刷新该插件的桌面组件实例。

## 权限总览入口（设置页）

- 位置：**设置 → AI 接入（OpenCode）** 区块内的 **「MCP 工具权限总览（只读 / 直接执行 / 需要确认）」**。
- 数据来源：`crates/appdock-ui/src/ai.rs` 的 `tool_permission_overview()`（内置 `MCP_TOOL_PERMISSIONS` + 已启用插件的 `mcpTools`）。
- 每行显示：名称、权限标签（灰/绿/黄）、工具名与说明。

## 当前实现状态与后续

- 权限表同时用于**文档/总览展示**，是一份「单一事实来源」清单；实际执行默认按工具名分支（`add_widget` 直接执行，`plan_*`/`confirm_plan` 走确认）。
- 尚未实现：
  - 按权限表在 `ai_execute_tool` 中统一强制校验/拦截；
  - 用户在设置页逐项自定义权限（例如把某个 `Confirm` 工具改为直接执行）及持久化。
