# AppDock 插件开发计划

> 定位：把 AppDock 控制台做成「一眼可见的本地信息面板 + 可交给 AI 调用的本地工具入口」。
> 约定：每个插件只依赖 `apiVersion: 1` 协议；UI 使用新枚举/表面时必须声明对应的 `minAppVersion`；所有外部密钥由用户配置，不内置、不入库。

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
| P0 | 跑通协议与插件骨架 | 系统监控、纯数据主题/语言包 | 待开发 |
| P1 | 打通只读行情 | 加密行情（公共接口无 Key） | 待开发 |
| P2 | 增加用户配置与持久化 | 自选列表、持仓/资产组合 | 待开发 |
| P3 | 主动通知与后台任务 | 价格提醒、RSS/更新源 | 待开发 |
| P4 | 本地工具与 AI 入口 | 服务探活、MCP 工具插件 | 待开发 |

---

## 二、通用开发基础设施（先做，避免每个插件重复踩坑）

- [x] **插件模板**：`plugins/_template`（`main.mjs` + `plugin.json` + `README.md`），按 README 改名复用；覆盖 render/action/state/settings/task/mcp 骨架。
- [x] **公共工具层**：`plugins/_shared/kit.mjs`（唯一入口，通过 `node plugins/_shared/sync.mjs` 同步到每个带 `entry` 的插件 `lib/kit.mjs`，`--check` 供 CI 校验）：
  - HTTP 请求封装：`httpJson` / `httpText` / `httpRequest`，超时、明确错误（网络失败 / 限流 / 无效数据）。
  - 缓存：`readCache` / `writeCache`，写入 `APPDOCK_PLUGIN_DATA_DIR`，带 TTL。
  - 配置读写：`loadSettings` / `saveSettings`（`settings.json`，默认值兜底）。
  - 错误约定：`fail(...)` / `PluginError` 统一 `{ ok: false, error, code, retryable, details }`，不把失败伪装成 0 或空数据。
  - 渲染辅助：`okUi` / `okResult` / `emitJson` / `emitTaskEvent` / `runPlugin` 分发；格式化与 sparkline：`formatPrice` / `formatPercent` / `formatRelativeTime` / `formatBytes` / `buildSparkline` 等。
- [x] **版本兼容清单**：`plugins/COMPATIBILITY.md`（逐插件记录用到的 UI 特性与 `minAppVersion`）。
- [x] **发布检查清单**：`plugins/CHECKLIST.md`；自动校验脚本 `node plugins/validate.mjs`（清单、图标、kit 同步、硬编码密钥特征、JS 入口语法），当前 10 个插件通过。
- [x] **宿主套件测试**：`crates/appdock-core/tests/plugins_suite.rs`（`cargo test -p appdock-core --test plugins_suite`）——用宿主真实解析器校验每个插件清单、`render`（widget/page）、只读 MCP 调用与未知 action 的错误形态。
- [x] **MCP 工具权限说明**：见 [mcp-permissions.md](mcp-permissions.md)（三档 `ReadOnly` / `Direct` / `Confirm`、工具清单与设置页总览入口）。
- [x] **小组件版式规范**（已应用到 `weather.forecast`、`crypto.ticker`、`stock.ticker`、`system.monitor`）：
  - 正文不再重复卡片标题；顶部只放副标题/状态徽标（`muted` 小字 + `badge`）。
  - 主视觉：关键数值用 `size: "title"` + `mono` + `tone: "default"`，说明文字 `micro` + `muted`。
  - 列表行：名称（`grow`）/ 数值（`mono`）/ 涨跌（`tone: ok|danger`）/ 操作按钮右对齐，行距统一 6、行内 gap 6。
  - 底部结构统一：`divider` → 输入行（`input grow` + `按钮` 同高）→ 更新时间（`micro muted grow`）+ `刷新` 按钮，不再单独占一行大按钮。

---

## 三、股票 / 加密货币插件

### 3.1 加密行情（P1，原型已出：`plugins/crypto.ticker`）

目标：只读、无 API Key、零配置即可显示。

- [x] 小组件：自选币种列表，列显示 现价 / 24h 涨跌幅 / 24h 高·低 / 成交额。
- [x] 数据源：CoinGecko `/coins/markets` 为主，Binance `data-api.binance.vision` 兜底（部分网络区域 `api.binance.com` 返回 451，需用公共数据域）。
- [x] 缓存 45s，避免每次 render 直接打网络；`refreshSecs: 30`。
- [x] 失败态：限流/断网时展示缓存并标注「缓存」+ 失败原因；无缓存返回 `{ ok: false }` 错误卡片，不把失败显示为 0。
- [x] 自选列表：卡片内输入框 + 添加/移除，按实例隔离持久化到数据目录；添加前先校验行情存在。
- [ ] 迷你趋势（sparkline）：需宿主图表能力，暂缺。
- [ ] 单币种详情页（24h 量、市值、最后更新时间）：可作为后续插件页。
- [ ] MCP 工具（P4 可选）：`get_quotes(symbols)`，AI 可查询行情。
- [ ] 测试：`crates/appdock-core/tests/crypto_ticker_proto_check.rs` 用宿主解析器校验清单与 render/action（临时校验，后续可转为正式测试）。

### 3.2 股票行情（P1，需先确认数据源）

目标：A 股 / 港股 / 美股自选行情。

- [ ] **数据源评审**（先于开发）：免费公开源普遍有延迟、限流或授权限制；先确认可用源及合规性，并允许用户配置代理。
- [ ] 小组件：自选列表，列显示 代码 / 现价 / 涨跌幅；支持多市场。
- [ ] 时区与交易时段：按用户本地时间显示，明确标注盘前/盘中/盘后。
- [ ] 延迟提示：数据源延迟时在卡片上显示「延迟」标记。
- [ ] 缓存与失败态同上，错误可见。
- [ ] MCP 工具（P4 可选）：`get_quotes(symbols)`。

### 3.3 持仓 / 资产组合（P2）

- [ ] 插件页：手动录入成本价、数量、币种/市场；支持 CSV 导入。
- [ ] 自动计算：浮盈、当日盈亏、资产分布占比、多币种折算。
- [ ] 加密钱包地址只读查余额（可选，按链/币种扩展）。
- [ ] 明确声明：不做券商自动同步，不提供投资建议，仅作记账展示。

### 3.4 价格提醒（P3）

- [ ] 插件页/小组件：设置上限、下限、涨跌幅阈值。
- [ ] 触发后通过 `messages` 写入活动中心（支持后续系统通知扩展）。
- [ ] 去重：同一阈值触发后进入静默，直到条件复位或用户确认。
- [ ] 依赖行情插件的数据层，可共用或拆分。

### 3.5 无网络依赖的小工具（P0/P2，可作为协议练手）

- [ ] 定投/复利/年化收益计算器。
- [ ] 汇率换算。
- [ ] 比特币减半倒计时、行情日历（财报日/宏观数据）。
- [ ] 这些插件零外部依赖，适合先验证 `input`、`changeAction`、`state` 补丁等声明式 UI 能力。

---

## 四、其他推荐插件

### 4.1 系统监控（P0，最推荐的首个小组件）

- [ ] 小组件：CPU / 内存 / 磁盘 / 网络 / 电池，`refreshSecs: 2~5`。
- [ ] 纯本地读取，无外部依赖，异常项高亮。
- [ ] 插件页（可选）：历史趋势小图。

### 4.2 网络 / 服务探活（P4）

- [ ] 插件页：HTTP 接口、端口、网站可用性列表，可增删。
- [ ] 异常变红并写入活动中心，带响应时间。
- [ ] 支持 `task` 做周期性检测或手动批量检测。

### 4.3 快捷命令 / 动作面板（P4）

- [ ] 插件页：常用脚本、打开目录、系统动作做成按钮，支持参数输入与 toast 反馈。
- [ ] 注意安全边界：只执行用户明确配置的命令，不接收外部网络数据作为命令内容。

### 4.4 文本工具（P2）

- [ ] 插件页：编码/解码、JSON 格式化、时间戳转换、正则测试。
- [ ] 使用 `input` + `changeAction` 实现输入即结果。

### 4.5 天气 / 空气质量（P2）

- [ ] 小组件：当前天气 + 未来几天；公开 API 无 Key 方案优先（如 Open-Meteo）。
- [ ] 显示数据更新时间与定位信息要求。

### 4.6 待办 / 番茄钟（P2）

- [ ] 参考现有 `notes` 插件做待办列表，支持勾选完成与存档。
- [ ] 番茄钟用 `task` 流式计时，进度事件驱动界面刷新。
- [ ] 待办、计时状态持久化到数据目录。

### 4.7 RSS / 更新源（P3）

- [ ] 插件页：订阅博客、GitHub Release、项目版本；`task` 拉取并展示更新日志。
- [ ] 已读/未读状态持久化。

### 4.8 主题与语言包（P0，零代码）

- [ ] 新增若干主题 + 语言包，验证纯数据插件流程并丰富插件市场。

### 4.9 纯 MCP 工具插件（P4）

- [ ] 本地文件/项目查询、配置表查询等只给 AI 调用的工具，不做 UI。
- [ ] `mcpTools` 用 `readOnly`/`destructive` 正确标注风险等级。

### 4.10 开发向小工具（P4）

- [ ] 端口占用查看：列出占用端口的进程与命令行，支持筛选。
- [ ] Git 分支状态：当前分支、未提交改动、与远端差异（只读展示）。
- [ ] 构建产物大小趋势：读取本地构建输出，记录历史并展示变化。

---

## 五、里程碑

- [ ] **M0**：插件模板 + 系统监控小组件 + 1 个主题/语言包。
- [ ] **M1**：加密行情（无 Key、带缓存与失败态），并完成 MCP `get_quotes`。
- [ ] **M2**：股票行情数据源评审 + 自选列表持久化。
- [ ] **M3**：持仓/资产组合页 + 价格提醒。
- [ ] **M4**：文本工具、天气、RSS、服务探活、纯 MCP 插件按需挑选推进。

---

## 六、风险与边界

- 行情数据可能延迟、限流或接口变更；必须有失败态和「最后更新时间」，不得把失败显示为 0。
- 免费股票源存在授权/合规不确定性；开发前先评审，必要时改为用户自带 Key 或官方数据源。
- 加密与股票插件只做展示与记账，不提供投资建议。
- 插件进程每次请求都是短进程，状态要持久化到数据目录，不要依赖进程内存。
- 密钥、代理、自选列表统一放用户数据目录，不写入插件安装目录、不入库。
