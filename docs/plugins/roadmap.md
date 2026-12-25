# AppDock 插件开发计划

> 定位：把 AppDock 控制台做成「一眼可见的本地信息面板 + 可交给 AI 调用的本地工具入口」。
> 约定：每个插件只依赖 `apiVersion: 1` 协议；UI 使用新枚举/表面时必须声明对应的 `minAppVersion`；所有外部密钥由用户配置，不内置、不入库。
>
> **状态说明**：`[x]` 表示已在仓库 `plugins/` 落地并可通过 `cargo test -p appdock-core --test plugins_suite` 与 `node plugins/validate.mjs`；`[ ]` 表示尚未实现。已完成的插件：`crypto.ticker`、`stock.ticker`、`weather.forecast`、`system.monitor`、`finance.tools`、`portfolio.tracker`、`price.alerts` 及两个主题、一个语言包。

## 插件形态速查

| 形态 | 清单字段 | 适用场景 |
| --- | --- | --- |
| 小组件（Widget） | `widgets` | 常驻桌面、按 `refreshSecs` 刷新的卡片 |
| 插件页（Page） | `pages` | 完整主内容区的列表、表单、详情 |
| 主题（Theme） | `themes` | 纯数据，无 `entry` |
| 语言包（Locale） | `locales` | 纯数据，无 `entry` |
| MCP 工具 | `mcpTools` | 只给 AI 调用，不展示 UI |

约束：同一插件 `widgets` 与 `pages` 不能同时声明；无 UI 时至少要有 `themes`/`locales`/`mcpTools`；有 `widgets`/`pages`/`mcpTools` 必须有 `entry`。

---

## 一、总览与优先级

| 阶段 | 目标 | 代表性插件 | 状态 |
| --- | --- | --- | --- |
| P0 | 跑通协议与插件骨架 | 系统监控、纯数据主题/语言包 | 已完成 |
| P1 | 打通只读行情 | 加密行情（公共接口无 Key）、股票行情 | 已完成 |
| P2 | 增加用户配置与持久化 | 自选列表、持仓/资产组合、金融工具、天气 | 已完成 |
| P3 | 主动通知与后台任务 | 价格提醒、RSS/更新源 | 部分完成（价格提醒已做；RSS 未做） |
| P4 | 本地工具与 AI 入口 | 服务探活、MCP 工具插件、快捷命令、开发工具 | 未开发 |

---

## 二、通用开发基础设施（先做，避免每个插件重复踩坑）

- [x] **插件模板**：`plugins/_template`（`main.mjs` + `plugin.json` + `README.md`），按 README 改名复用；覆盖 render/action/state/settings/task/mcp 骨架。
- [x] **公共工具层**：`plugins/_shared/kit.mjs`（唯一入口，通过 `node plugins/_shared/sync.mjs` 同步到每个带 `entry` 的插件 `lib/kit.mjs`，`--check` 供 CI 校验）：
  - HTTP 请求封装：`httpJson` / `httpText` / `httpRequest`，超时、明确错误（网络失败 / 限流 / 无效数据）。
  - 缓存：`readCache` / `writeCache`，写入 `APPDOCK_PLUGIN_DATA_DIR`，带 TTL。
  - 配置读写：`loadSettings` / `saveSettings`（`settings.json`，默认值兜底）。
  - 错误约定：`fail(...)` / `PluginError` 统一 `{ ok: false, error, code, retryable, details }`，不把失败伪装成 0 或空数据。
  - 渲染辅助：`okUi` / `okResult` / `emitJson` / `emitTaskEvent` / `runPlugin` 分发；格式化与 sparkline：`formatPrice` / `formatPercent` / `formatRelativeTime` / `formatBytes` / `buildSparkline` 等。
- [x] **版本兼容清单**：`plugins/COMPATIBILITY.md`（逐插件记录用到的 UI 特性与 `minAppVersion`；只列已存在的插件，`validate.mjs` 校验目录存在）。
- [x] **发布检查清单**：`plugins/CHECKLIST.md`；自动校验脚本 `node plugins/validate.mjs`（清单、图标、kit 同步、硬编码密钥特征、JS 入口语法），当前 11 个插件目录通过。
- [x] **宿主套件测试**：`crates/appdock-core/tests/plugins_suite.rs`（`cargo test -p appdock-core --test plugins_suite`）——用宿主真实解析器校验每个插件清单、`render`（widget/page）、只读 MCP 调用与未知 action 的错误形态。
- [x] **MCP 工具权限说明**：见 [mcp-permissions.md](mcp-permissions.md)（三档 `ReadOnly` / `Direct` / `Confirm`、工具清单与设置页总览入口）。
- [x] **小组件版式规范**（已应用到 `weather.forecast`、`crypto.ticker`、`stock.ticker`、`system.monitor`）：
  - 正文不再重复卡片标题；顶部只放副标题/状态徽标（`muted` 小字 + `badge`）。
  - 主视觉：关键数值用 `size: "title"` + `mono` + `tone: "default"`，说明文字 `micro` + `muted`。
  - 列表行：名称（`grow`）/ 数值（`mono`）/ 涨跌（`tone: ok|danger`）/ 操作按钮右对齐，行距统一 6、行内 gap 6。
  - 底部结构统一：`divider` → 输入行（`input grow` + `按钮` 同高）→ 更新时间（`micro muted grow`）+ `刷新` 按钮，不再单独占一行大按钮。
  - 天气卡片已改为 `hideHeader: true` 自绘标题行，添加/刷新按钮位于卡片右上角；编辑态输入框用 `compact: true` 轻量样式。
- [x] **错误提示规范**：插件与组件的用户操作失败统一走全局通知（右下角 Toast + 活动中心记录，`Notification`/`Notice` 通道），不在卡片/页面内渲染会占位的错误条；组件内只保留数据状态类提示（刷新失败「显示上次结果」）。
- [x] **插件上架流程**：本仓库 `plugins/` 的插件要进入插件市场，需在官方仓库 `EasyGame-Vac/appdock-plugins` 的 `appdock-plugins.json` 与 `index.json` 登记条目（并补 README）。

---

## 三、股票 / 加密货币插件

### 3.1 加密行情（P1，已完成：`plugins/crypto.ticker`）

目标：只读、无 API Key、零配置即可显示。

- [x] 小组件：自选币种列表，列显示 现价 / 24h 涨跌幅 / 24h 高·低 / 成交额。
- [x] 数据源：CoinGecko `/coins/markets` 为主，Binance `data-api.binance.vision` 兜底（部分网络区域 `api.binance.com` 返回 451，需用公共数据域）。
- [x] 缓存 45s，避免每次 render 直接打网络；`refreshSecs: 30`。
- [x] 失败态：限流/断网时展示缓存并标注「缓存」+ 失败原因；无缓存返回 `{ ok: false }` 错误卡片，不把失败显示为 0。
- [x] 自选列表：卡片内输入框 + 添加/移除，按实例隔离持久化到数据目录；添加前先校验行情存在。
- [x] 迷你趋势（sparkline）：小组件行内与详情页用等宽 Unicode 趋势条（`buildSparkline`）。
- [x] 单币种详情视图：24h 高/低/成交额/流通市值/数据源/更新时间（卡片内详情视图，非独立页面）。
- [x] MCP 工具：`get_quotes(symbols, force?)`，AI 可查询行情。
- [x] 测试：宿主套件测试 `plugins_suite` 覆盖清单/`render`/只读 MCP 调用/未知 action 错误形态（早期 `crypto_ticker_proto_check.rs` 已并入正式套件）。

### 3.2 股票行情（P1，已完成：`plugins/stock.ticker`）

目标：A 股 / 港股 / 美股自选行情。

- [x] **数据源**：Yahoo Finance 公共查询接口（作为只读数据源，**有延迟**），`settings.json` 可配置 `apiBaseUrl` / `timeoutMs` / `cacheTtlSecs` / `delayMinutes`。
- [x] 小组件：自选列表，列显示 代码 / 现价 / 涨跌幅；支持多市场（`AAPL`、`0700.HK`、`600519.SH`）。
- [x] 时区与交易时段：按市场估算 盘前/盘中/盘后/休市 并标注（`marketSession`）。
- [x] 延迟提示：卡片上显示「延迟」徽标。
- [x] 缓存与失败态同上，错误可见、保留缓存并标注「缓存」。
- [x] MCP 工具：`get_quotes(symbols, force?)`。
- [ ] **数据源合规评审**：免费公开源的授权/合规结论尚未落档；如后续要发布正式插件市场版本，需补充结论或改为用户自带 Key 方案。

### 3.3 持仓 / 资产组合（P2，已完成：`plugins/portfolio.tracker`）

- [x] 插件页：手动录入成本价、数量、币种/市场；支持 CSV 导入（`import-csv`）。
- [x] 自动计算：浮盈、资产分布占比、多币种折算（按 `fxRates` 离线默认值折算）。
- [x] 加密钱包地址只读查余额（BTC 用 mempool.space、ETH 用 BlockCypher 等）。
- [x] 明确声明：不做券商自动同步，不提供投资建议，仅作记账展示。
- [ ] 当日盈亏：目前依赖手工录入 `dayChangePct`（默认 0），**未接实时行情**；实时现价/当日涨跌可作为后续增强。
- [x] 上架：README 已补，已在 `EasyGame-Vac/appdock-plugins` 的 `appdock-plugins.json` 与 `index.json` 登记，并已安装到开发版验证可加载。

### 3.4 价格提醒（P3，已完成：`plugins/price.alerts`）

- [x] 插件页：设置上限、下限、涨跌幅阈值（`above` / `below` / `change_abs`）。
- [x] 触发后通过 `messages` 写入活动中心。
- [x] 去重：同一阈值触发后进入静默，直到条件复位或用户确认（`silenced` / 确认复位）。
- [x] 支持 `task` 批量检查（`start-check-task` → `check-task`）。
- [ ] **自动定时检查**：依赖宿主周期性触发或后台任务，目前只能手动「立即检查」或手动发起 task。
- [ ] 依赖行情插件的数据层：目前自带 CoinGecko 拉取，未与行情插件共享数据层。
- [x] 上架：README 已补，已在 `EasyGame-Vac/appdock-plugins` 的 `appdock-plugins.json` 与 `index.json` 登记，并已安装到开发版验证可加载。

### 3.5 无网络依赖的小工具（已完成：`plugins/finance.tools`）

- [x] 定投/复利/年化收益计算器（`dca` / `compound` 页签）。
- [x] 汇率换算（`fx` 页签，可保存自定义汇率）。
- [x] 比特币减半倒计时、行情日历（`calendar` 页签，可增删事件）。
- [x] 这些插件零外部依赖，验证了 `input`、`changeAction`、`state` 补丁等声明式 UI 能力。
- [x] 上架：README 已补，已在 `EasyGame-Vac/appdock-plugins` 的 `appdock-plugins.json` 与 `index.json` 登记，并已安装到开发版验证可加载。

---

## 四、其他推荐插件

### 4.1 系统监控（P0，已完成：`plugins/system.monitor`）

- [x] 小组件：CPU / 内存 / 磁盘 / 网络 / 电池，`refreshSecs: 3`。
- [x] 纯本地读取，无外部依赖，异常项高亮（CPU/磁盘/电池阈值告警）。
- [ ] 插件页（可选）：历史趋势小图（当前只有卡片内等宽 Unicode 趋势条，无独立历史页）。

### 4.2 网络 / 服务探活（P4，未开发）

- [ ] 插件页：HTTP 接口、端口、网站可用性列表，可增删。
- [ ] 异常变红并写入活动中心，带响应时间。
- [ ] 支持 `task` 做周期性检测或手动批量检测。

### 4.3 快捷命令 / 动作面板（P4，未开发）

- [ ] 插件页：常用脚本、打开目录、系统动作做成按钮，支持参数输入与 toast 反馈。
- [ ] 注意安全边界：只执行用户明确配置的命令，不接收外部网络数据作为命令内容。

### 4.4 文本工具（P0，未开发）

- [ ] 插件页：编码/解码、JSON 格式化、时间戳转换、正则测试。
- [ ] 使用 `input` + `changeAction` 实现输入即结果。

### 4.5 天气 / 空气质量（P2，已完成：`plugins/weather.forecast`）

- [x] 小组件：当前天气 + 未来 3 天预报；公开 API 无 Key 方案（Open-Meteo）。
- [x] 显示数据更新时间与定位信息要求（城市名可搜索/切换，多城市列表）。
- [x] MCP 工具：`get_weather(city, days?)`。

### 4.6 待办 / 番茄钟（P2，未开发）

- [ ] 参考现有 `notes` 插件做待办列表，支持勾选完成与存档。
- [ ] 番茄钟用 `task` 流式计时，进度事件驱动界面刷新。
- [ ] 待办、计时状态持久化到数据目录。

### 4.7 RSS / 更新源（P3，未开发）

- [ ] 插件页：订阅博客、GitHub Release、项目版本；`task` 拉取并展示更新日志。
- [ ] 已读/未读状态持久化。

### 4.8 主题与语言包（P0，已完成部分）

- [x] 新增主题 `theme.slate-amber`、`theme.forest-mint` 与语言包 `locale.ja-JP`，验证纯数据插件流程。
- [ ] 继续扩充主题/语言包（更多配色与语言，按需）。

### 4.9 纯 MCP 工具插件（P4，未开发）

- [ ] 本地文件/项目查询、配置表查询等只给 AI 调用的工具，不做 UI。
- [ ] `mcpTools` 用 `readOnly`/`destructive` 正确标注风险等级。

### 4.10 开发向小工具（P4，未开发）

- [ ] 端口占用查看：列出占用端口的进程与命令行，支持筛选。
- [ ] Git 分支状态：当前分支、未提交改动、与远端差异（只读展示）。
- [ ] 构建产物大小趋势：读取本地构建输出，记录历史并展示变化。

---

## 五、里程碑

- [x] **M0**：插件模板 + 系统监控小组件 + 1 个主题/语言包。
- [x] **M1**：加密行情（无 Key、带缓存与失败态），并完成 MCP `get_quotes`。
- [x] **M2**：股票行情 + 自选列表持久化（数据源为 Yahoo 公共接口，合规结论待补）。
- [x] **M3**：持仓/资产组合页 + 价格提醒（已上架；实时盈亏/定时检查为后续）。
- [ ] **M4**：文本工具、RSS、服务探活、快捷命令、纯 MCP 插件、开发小工具、待办/番茄钟按需推进。

---

## 六、风险与边界

- 行情数据可能延迟、限流或接口变更；必须有失败态和「最后更新时间」，不得把失败显示为 0。
- 免费股票源存在授权/合规不确定性；上线前需评审，必要时改为用户自带 Key 或官方数据源。
- 加密与股票插件只做展示与记账，不提供投资建议。
- 插件进程每次请求都是短进程，状态要持久化到数据目录，不要依赖进程内存。
- 密钥、代理、自选列表统一放用户数据目录，不写入插件安装目录、不入库。
- 本仓库的插件未自动同步到官方目录：要进插件市场，需在 `EasyGame-Vac/appdock-plugins` 的 `appdock-plugins.json` / `index.json` 登记并补 README。
