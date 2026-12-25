# 插件版本兼容清单

所有插件均基于 `apiVersion: 1`。因宿主严格拒绝未知 UI 枚举（`variant` / `surface` / `icon` 等），使用较新 UI 特性的插件必须声明对应 `minAppVersion`。

| 插件 ID | 形态 | 用到的较新 UI / 协议特性 | `minAppVersion` |
| --- | --- | --- | --- |
| `example.template` | Widget + MCP | `mcpTools`、`task` | `0.3.1` |
| `system.monitor` | Widget | `progress`、`mono`、等宽 Unicode 趋势条 | `0.3.1` |
| `theme.slate-amber` | Theme（纯数据） | `themes` | `0.3.1` |
| `theme.forest-mint` | Theme（纯数据） | `themes` | `0.3.1` |
| `locale.ja-JP` | Locale（纯数据） | `locales` | `0.3.1` |
| `crypto.ticker` | Widget + MCP | `mcpTools`、详情视图、等宽 sparkline | `0.3.1` |
| `stock.ticker` | Widget + MCP | `mcpTools`、市场时段/延迟 badge | `0.3.1` |
| `finance.tools` | Page | `variant: "tab"`、`changeAction`、`select`、`checkbox` | `0.3.1` |
| `portfolio.tracker` | Page | `variant: "tab"`、`surface: "selected"`、`dialog`、`select` | `0.3.1` |
| `price.alerts` | Page | `variant: "tab"`、`messages`、`task`、`checkbox` | `0.3.1` |
| `text.tools` | Page | `variant: "tab"`、`changeAction`（实时防抖） | `0.3.1` |
| `weather.forecast` | Widget | `badge`、缓存/失败态提示 | `0.3.1` |
| `todo.pomodoro` | Widget | `variant: "tab"`、`checkbox`、`task` 流式计时 | `0.3.1` |
| `rss.reader` | Page | `variant: "tab"`、`task`、`messages`、`markdown` | `0.3.1` |
| `service.probe` | Page | `surface: "ok-tint"` / `"danger-tint"`、`task`、`messages` | `0.3.1` |
| `quick.actions` | Page | `dialog` 二次确认、参数化安全命令 | `0.3.1` |
| `local.mcp-tools` | MCP（无 UI） | 仅 `mcpTools`、`readOnly: true` | `0.3.1` |
| `dev.toolbox` | Page | `variant: "tab"`、`mono`、历史体积 sparkline | `0.3.1` |
