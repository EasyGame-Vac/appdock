# 插件版本兼容清单

所有插件均基于 `apiVersion: 1`。因宿主严格拒绝未知 UI 枚举（`variant` / `surface` / `icon` 等），使用较新 UI 特性的插件必须声明对应 `minAppVersion`。

> 本表只列**当前仓库里实际存在的插件**；尚未实现的插件（规划中的 `text.tools`、`todo.pomodoro`、`rss.reader`、`service.probe`、`quick.actions`、`local.mcp-tools`、`dev.toolbox` 等）不在此表，见 [roadmap.md](../../docs/plugins/roadmap.md)。新增或删除插件时同步本表；`node plugins/validate.mjs` 会校验表中每个插件目录都真实存在。

| 插件 ID | 形态 | 用到的较新 UI / 协议特性 | `minAppVersion` |
| --- | --- | --- | --- |
| `example.template`（`_template/`） | Widget + MCP | `mcpTools`、`task` | `0.3.1` |
| `system.monitor` | Widget | `progress`、`mono`、等宽 Unicode 趋势条（`buildSparkline`） | `0.3.1` |
| `theme.slate-amber` | Theme（纯数据） | `themes` | `0.3.1` |
| `theme.forest-mint` | Theme（纯数据） | `themes` | `0.3.1` |
| `locale.ja-JP` | Locale（纯数据） | `locales` | `0.3.1` |
| `crypto.ticker` | Widget + MCP | `mcpTools`、详情视图、`variant: "row"`、`surface: "panel"` / `"muted"`、等宽 sparkline | `0.3.1` |
| `stock.ticker` | Widget + MCP | `mcpTools`、市场时段/延迟 badge | `0.3.1` |
| `finance.tools` | Page | `variant: "tab"`、`changeAction`、`select`、`progress` | `0.3.1` |
| `portfolio.tracker` | Page | `variant: "tab"`、`surface: "panel"` / `"card"`、`dialog`、`select`、`progress` | `0.3.1` |
| `price.alerts` | Page | `messages`、`task`、`checkbox`、`select` | `0.3.1` |
| `weather.forecast` | Widget | `badge`、缓存/失败态提示、`hideHeader` 自绘标题行、`input compact` | `0.3.1` |

## 说明

- `weather.forecast` 的 `input compact: true` 与小组件 `hideHeader: true` 是本仓库为 AppDock `0.3.1` 之后新增的声明式 UI 能力：旧宿主会忽略未知的 `compact` 字段（退回默认 34px 输入框），`hideHeader` 属于 widget 清单字段（旧宿主忽略时仍显示默认标题行）。两者都向后兼容，因此 `minAppVersion` 保持 `0.3.1`；待 AppDock 发版正式包含这两个字段后，再按「先发客户端、再发依赖它的插件」的约定在需要时提高 `minAppVersion`。
- `_template` 的清单 `id` 是 `example.template`，属于模板示例，不随插件发布。
