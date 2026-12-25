# AppDock 插件模板（`example.template`）

复制本目录为新插件目录后，按顺序修改：

1. 修改 `plugin.json` 的 `id`、`name`、`description`、`widgets`（或替换为 `pages` / 纯 `themes` / 纯 `locales` / 仅 `mcpTools`）。
2. 修改 `main.mjs` 的 `PLUGIN_ID` 与业务逻辑。
3. 如更新了 `plugins/_shared/kit.mjs`，运行 `node plugins/_shared/sync.mjs` 同步 `lib/kit.mjs`。
4. 运行 `node plugins/validate.mjs` 检查清单、图标、敏感信息与同步状态。
