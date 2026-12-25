# 插件发布检查清单

发布或收录新插件前逐项核对（可运行 `node plugins/validate.mjs` 自动检查前 6 项）：

- [ ] **清单 ID 合法**：≤64 字符，仅字母/数字/`.`/`_`/`-`，不以 `.` 或 `core.` 开头，仓库内唯一。
- [ ] **协议与形态互斥**：`apiVersion: 1`；`widgets` 与 `pages` 不同时声明；无 UI 插件必须声明 `themes` / `locales` / `mcpTools` 之一。
- [ ] **图标在白名单**：`widgets[].icon` / `pages[].icon` 及 UI 树内 `icon` 均属于 `ALLOWED_ICONS`。
- [ ] **最低版本声明**：使用了 `tab`/`row`、`selected`/`ok-tint`/`danger-tint` 等较新特性的插件声明 `minAppVersion`。
- [ ] **公共工具自包含**：每个有 `entry` 的插件自带最新 `lib/kit.mjs`（不跨目录 `import ../_shared`）。
- [ ] **无硬编码密钥**：不内置 API Key、Token、私钥或内部代理；外部密钥统一读 `APPDOCK_PLUGIN_DATA_DIR/settings.json`。
- [ ] **失败可见**：网络/限流/配置缺失/解析错误返回 `{ ok: false, error, code, retryable, details }` 或保留缓存并显式标注「缓存」与原因，不伪装成 `0` 或空数据。
- [ ] **安装确认与数据保留**：通过宿主标准安装流程经用户确认；更新/卸载不删除 `APPDOCK_PLUGIN_DATA_DIR`。
- [ ] **MCP 风险标注**：只读工具标 `readOnly: true`，破坏性工具标 `destructive: true`，不可同时为 `true`。
- [ ] **宿主真实解析器校验**：通过 `cargo test -p appdock-core --test plugins_suite` 验证清单与离线 `render`/`action`/`task`/`mcp`。
