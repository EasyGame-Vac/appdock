# AppDock

**像二游启动器一样的 PC 软件站台** —— 用 Rust + [Rune](https://github.com/anomalyco/rune) 写的原生 GPU 渲染桌面客户端。

> 当前状态：Windows 桌面客户端原型，已接入真实本机能力——本机软件扫描、真实图标、启动 / 卸载、winget 检查与更新、系统壁纸、插件系统、活动中心与签名自动更新；控制台桌面默认不铺任何软件，由用户按需手动添加。

![AppDock 首页](assets/screenshots/home.png)

| 有可用更新 | 更新中心 |
| --- | --- |
| ![有可用更新](assets/screenshots/update.png) | ![更新中心](assets/screenshots/update-center.png) |

## 特性

- **一体化顶栏**：自定义标题栏风格，把品牌、全局页面下拉、搜索框、更新中心 / 插件市场 / 活动中心 / 设置四个固定入口与窗口控制收进同一行，图标悬停显示按钮说明；控制台页的「编辑桌面 / 添加小部件」位于固定入口左侧，中间以竖线分隔；搜索框只在软件库页面显示，空白区域可拖动窗口、双击最大化。
- **控制台桌面**：统一网格承载系统功能、内置 / 外部插件小组件、App 图标与文件夹；支持编辑模式拖拽排序、调整大小、合并 / 重命名 / 解散文件夹、长按 App 操作菜单（查看详情 / 移除 / 卸载 / 启动 / 打开目录 / 检查更新），以及文件夹面板与重命名弹窗。**默认不自动铺任何软件**：可在软件详情「添加到桌面」、小部件面板「添加应用」，或**右键桌面空白处搜索已安装软件**（按名称 / 发布者 / 软件 ID，自动聚焦搜索框）手动添加；底部 Dock 只显示手动固定项，不再自动补齐热门或运行中软件。
- **内置小部件插件**：控制台的「本地项目 / 笔记 / 音乐」分别注册为内置插件（`core.dev-projects` / `core.notes` / `core.music`），在宿主进程内用原生 Rust 组件渲染，与外部插件的控制台小组件共用同一套 `DeskItemKind::Plugin` 宿主模型、尺寸约束与持久化配置；设置页的插件列表中以内置插件只读展示。
- **活动中心**：顶栏铃铛入口统一收拢消息提示与后台任务（消息 / 任务双 Tab，未读与运行中角标），宿主拥有 ID、同来源同 key 去重、已读/清理、限额、取消、错误展示与 `%APPDATA%\AppDock\activity.json` 持久化；软件扫描、检查更新、winget 更新队列与 AppDock 自更新自动同步为任务，并在完成、失败或取消时生成消息。
- **软件库与真实软件管理**：扫描本机注册表卸载项、开始菜单快捷方式与 Store / UWP 应用；读取真实应用图标，按分类 / 可更新 / 运行中筛选与分页搜索；独立软件详情页支持启动、结束运行、卸载、检查更新、更新、打开安装目录与添加到桌面，运行状态由本机进程检测同步。
- **更新中心与自更新**：winget 检查更新、单项 / 队列更新、实时进度条与本次已更新记录；AppDock 自更新通过 GitHub Releases 上经 Ed25519 签名的更新清单下载校验，退出后由 `--apply-update` 助手换包并重启，支持 Windows 安装器打包。
- **插件系统**：外部进程插件（Node / Python / exe）通过 stdin/stdout JSON 与声明式 UI 协议接入；单个插件选择一种形态——**全局页面**（与内置的「控制台」「软件库」同级，统一在顶栏页面下拉切换，例如示例 Git 项目管理页面）或**控制台小组件**；插件还可在 `render` / `action` 响应中上报活动中心消息，或通过 NDJSON 流式任务上报进度、日志与结果。设置页 / 插件市场支持官方索引发现、直接 GitHub 仓库安装、更新预览与覆盖安装、来源记录、检查更新和卸载（详见 [plugin-system.md](docs/plugin-system.md)）。
- **统一动效**：`theme.rs` 集中定义 hover / press / spring / transition 与 Toast 入场 token；页面与详情切换轻浮入、抽屉 / 设置 / 活动中心侧滑、居中弹窗缩放上浮、底部面板上滑、下拉菜单展开、列表项淡入、Toast 一次性浮入、扫描 / 检查 / 读取中的图标旋转或脉冲；音乐进度按约 30fps 刷新避免跳步。即使 Windows 关闭「动画效果」，AppDock 也按自身动效规范播放。
- **系统壁纸背景**：全应用根视图显示当前 Windows 桌面壁纸并叠加随主题变化的遮罩；编辑桌面时可切换「系统壁纸 · 标准 / 系统壁纸 · 通透 / 纯色背景」与遮罩强度。
- **设置与持久化**：外观主题（跟随系统 / 浅色 / 深色）、配色主题（Graphite / Ocean / Forest / Amber / Rose / GitHub）、自动检查更新、检测运行中的软件、显示 Store / UWP 应用、插件管理、自更新与关于信息；设置、控制台桌面、活动记录、插件配置、更新状态与播放列表保存到 `%APPDATA%\AppDock`。
- **细节**：Toast 通知、`Ctrl+K` 切换到软件库并聚焦搜索、`Esc` 关闭弹窗 / 菜单、右键空白处菜单、扫描与检查更新的计时反馈、hover / press 视觉反馈。
- **面向 Agent 的自检**：内置多个无头场景（`--scene`，用 `--list-scenes` 查看），支持 `--snap` 截图、`--tree` 元素树、`--script` 脚本回放与 `--prefer reduce-motion` 校验。

## 技术栈与架构

- **UI 框架**：[Rune](https://github.com/anomalyco/rune)（`anomalyco/rune`，钉在 `dev` 的固定 rev），Rust 1.99.1。
- **客户端思路**：借鉴 OpenCode 最新客户端（Rune）——原生 Rust、无 Electron / DOM / 启动期 Chromium，同一套组件代码为以后编译到 `wasm32` / WebGPU 网页版留好余地。
- **组件式分层**：组件是普通的 Rust 函数 `fn(&AppState, ...) -> El`，不持有本地状态；状态统一在 `AppState`（领域状态 `Dock` + `ConsoleState` + `PluginState` + `ActivityState` + 设置等），事件只做状态变更，Rune 负责重算视图与保留 key 状态。

```
appdock/
├─ apps/desktop/              # 薄壳：AppSpec + poll（扫描/更新/任务/Toast）+ on_key + 无头场景
├─ crates/
│  ├─ appdock-core/           # 领域层（不依赖 Rune）
│  │  ├─ scan.rs              # 扫描注册表卸载项 / 开始菜单 / Store 应用
│  │  ├─ winget.rs            # winget 检查更新、升级与输出解析
│  │  ├─ running.rs           # 运行中软件检测
│  │  ├─ actions.rs           # 启动、卸载、打开目录 / URL 等本机动作
│  │  ├─ plugins.rs           # 插件协议、清单校验与外部进程调用
│  │  ├─ github.rs            # 插件市场 GitHub 索引 / 仓库下载辅助
│  │  ├─ wallpaper.rs         # 读取当前系统壁纸
│  │  └─ dock.rs / data.rs    # Dock 状态、动作、tick()、模型与单元测试
│  ├─ appdock-icons/          # 从 exe / dll / ico / AppsFolder 提取真实图标（Win32 FFI）
│  ├─ appdock-procs/          # 枚举本机进程（PID + 路径），供运行中检测
│  └─ appdock-ui/             # 组件层
│     ├─ theme.rs             # 颜色 / 动效 / 字号 / 字重 token
│     ├─ icons.rs             # SVG 图标目录（Rune 静态 Icon）
│     ├─ art.rs               # 程序化封面与图标块
│     ├─ lib.rs               # AppState、设置、动作与业务回调
│     ├─ console.rs           # 控制台桌面状态、布局、文件夹与持久化
│     ├─ activity.rs          # 活动中心模型：消息 / 任务、去重、限额、持久化
│     ├─ plugins.rs           # 插件宿主状态机（组件 + 顶级页面 + 外部任务）
│     ├─ plugin_market.rs     # 插件市场 / GitHub 安装更新状态
│     ├─ devctl.rs            # 本地项目（devctl）组件数据
│     ├─ update.rs            # AppDock 签名自更新
│     ├─ pages.rs             # 内置页面与插件页面注册表
│     └─ components/
│        ├─ topbar.rs         # 一体化顶栏：品牌、页面下拉、软件库搜索、固定入口与窗口控制
│        ├─ sidebar.rs        # 软件库分类、筛选、存储占用、扫描状态
│        ├─ library.rs        # 软件库列表、分页、空状态
│        ├─ detail.rs         # 软件详情页与详情弹窗
│        ├─ drawer.rs         # 更新中心弹窗
│        ├─ modal.rs          # 卸载确认弹窗
│        ├─ settings.rs       # 设置面板
│        ├─ plugin_market.rs  # 插件市场弹窗
│        ├─ plugin_page.rs    # 顶级插件页面渲染器
│        ├─ activity_center.rs# 活动中心弹窗（消息 / 任务 Tab）
│        ├─ toasts.rs         # 右下角 Toast
│        ├─ common.rs         # 公共小组件
│        ├─ mod.rs            # 根视图组合与浮层编排
│        └─ console/          # 控制台桌面：mod / items / overlays / picker / widgets/
├─ examples/plugins/          # 示例外部插件（demo 计数器 + 消息/任务，git 页面）
├─ design/mockup.html         # 最初的网页设计稿（本地 HTML 原型）
├─ docs/plugin-system.md      # 插件系统协议与安全说明
├─ scripts/dev.ps1            # Windows 本机构建辅助（自动定位 MSVC / SDK 库）
└─ Cargo.toml                 # workspace
```

## 快速开始

要求：Windows 10/11 x64（Linux / macOS 理论可用但未验证）、Visual Studio 2022 的 C++ 生成工具与 Windows SDK，Rust 版本会由 `rust-toolchain.toml` 自动选定为 `1.99.1`。

```powershell
# 运行桌面客户端
cargo run -p appdock-desktop

# 运行核心层 / 界面层单元测试
cargo test -p appdock-core
cargo test -p appdock-ui
```

如果命令行找不到 `link.exe`（常见于没有安装 Windows SDK 的机器），可以用仓库自带脚本，它会自动定位 MSVC 和 SDK 库：

```powershell
.\scripts\dev.ps1 run -p appdock-desktop
.\scripts\dev.ps1 test -p appdock-core
.\scripts\dev.ps1 build -p appdock-desktop
```

若本机确实缺 Windows SDK，脚本会回退读取 `%USERPROFILE%\.appdock\winsdk`（从 NuGet 包 `Microsoft.Windows.SDK.CPP.x64` 解压出的 `ucrt` / `um` 库目录）；安装了 Visual Studio 的 Windows SDK 组件后即可直接使用 `cargo`。

### 无头快照与场景

```powershell
cargo run -p appdock-desktop -- --scene update --snap target/update.png --size 1440x900
cargo run -p appdock-desktop -- --scene drawer --snap target/drawer.png --size 1440x900
```

可用场景见 `--list-scenes`：`home`、`console`、`console-apps`、`console-edit`、`console-picker`、`console-menu`、`console-folder`、`console-modal`、`library`、`detail`、`picker`、`plugin`、`plugin-page`、`plugin-market`、`plugin-github`、`devlogs`、`update`、`drawer`、`search`、`uninstall`、`hero-update`、`settings`、`activity`、`activity-tasks`、`toast`。也支持 `--tree target/tree.json` 导出元素树、`--script` 回放点击 / 右键 / 输入脚本（按元素 key 或坐标定位）与 `--prefer reduce-motion` 验证动效降级。

### 活动中心与插件消息 / 任务协议

- **活动中心状态**：宿主统一分配消息 / 任务 ID，负责未读、清理、去重（同来源 + 同 `key` 消息 upsert）、限额（200 条消息 / 100 个任务 / 每任务 160 行日志）、任务取消与持久化；启动时上次未结束的任务会标记为「应用退出，任务已中断」。外部任务取消时会 kill 子进程，退出应用前也会取消并短暂等待任务进程结束。
- **插件消息**：`render` / `action` 成功响应可附带 `messages` 数组（每次最多 8 条），条目字段为可选 `key`（字母数字 / 点 / 下划线 / 中划线，用于去重）、`level`（`info` / `success` / `warn` / `error`）、`title`（必填，≤120 字符）、可选 `body`（≤2000 字符）与可选 `actions`（最多 4 条 `{label, action, args?}`；点击时宿主向对应小组件 / 插件页面派发该 `action`）。消息会进入活动中心并增加未读角标；内容未变时重复上报不会把已读消息重新变未读。
- **插件流式任务**：`action` 响应可附带 `task` 对象 `{title, subtitle?, action, args?, cancelable?}`。宿主随后以 stdin 传入 `{"method":"task","taskId":…,"pluginId":…,"action":…,"args":…,"state":…}` 启动插件，插件在 stdout 逐行输出 NDJSON（每行一个对象）：`{"event":"progress","progress":0.5,"message":"…"}`、`{"event":"log","text":"…"}`，结束时输出 `{"event":"done","message":"…","toast":"…"}` 或 `{"event":"error","error":"…"}`。宿主实时更新任务进度、状态与日志（任务面板显示最近日志），完成 / 失败 / 取消都会生成消息；非法 JSON、未知事件、非零退出、超时（600 秒）都会以失败状态与原始错误可见。示例见 `examples/plugins/demo`（「发消息」「导出」按钮）。

## 当前状态与边界

- 主要面向 **Windows 10/11 x64**：本机软件扫描、真实图标提取、运行中进程检测与图标 / 壁纸读取目前依赖 Windows API（`appdock-icons` / `appdock-procs`）；Linux / macOS 未完整验证。
- 软件列表、图标、启动、结束运行、卸载、检查更新与 winget 升级均作用于真实本机；卸载与升级由软件自带卸载程序 / winget 执行，可能触发 UAC 并受网络与 winget 输出影响。升级失败会在更新中心 / 详情页与 Toast 中展示原因。
- 默认控制台桌面只包含系统功能、本地项目、笔记、音乐与演示插件等小组件，**不会自动添加已安装软件**；桌面 App 只能通过用户手动添加（右键空白处搜索添加、详情页“添加到桌面”或“添加小部件 → 添加应用”）。
- 配置保存在 `%APPDATA%\AppDock`（`settings.ini`、`console.ini`、`activity.json`、`plugins.ini`、`plugin-sources.json`、`plugins/`、`music-playlist.txt` 等）；桌面 App 列表、文件夹、小组件与外观设置重启后保留。
- 外部插件会在本机以当前用户权限执行任意代码，安装前会展示 `plugin.json` 与入口命令，请只安装可信来源。
- 尚无共享后台服务与 `apps/web` 构建；Linux / macOS 与移动端不在当前验证范围。

## Roadmap

- [x] 本机软件扫描、真实图标提取、启动 / 结束运行、卸载、winget 检查更新与升级、打开安装目录
- [x] 单实例、Windows 安装器打包与 Ed25519 签名的自动更新
- [x] 插件系统（全局页面 + 控制台小组件 + 外部任务 / 消息）、插件市场与 GitHub 安装更新
- [x] 活动中心（消息 / 任务）、系统壁纸背景与持久化设置
- [ ] 本地后台服务（对齐 OpenCode 的共享服务思路）：提供 HTTP + SSE/WS 事件流与 `service.json` 发现
- [ ] `apps/web`：同一套核心编译到 `wasm32` / WebGPU
- [ ] 托盘、开机自启与启动项管理
- [ ] Linux / macOS 完整适配（图标、进程、壁纸与安装包）
- [ ] 插件 / provider：封面来源、更新来源、收藏与自定义分组、封面缓存

## License

AppDock 采用双许可：

- **开源许可**：[GNU Affero General Public License v3.0](LICENSE)（SPDX：`AGPL-3.0-only`）。可以自由使用、修改和分发；如果分发 AppDock 或其修改版本，或通过网络向用户提供修改版本，需要按 AGPL-3.0 公开对应源代码。
- **商业许可**：如需在闭源/专有产品中使用，或希望豁免 AGPL-3.0 的开源义务，请通过 GitHub [@EasyGame-Vac](https://github.com/EasyGame-Vac) 联系作者获取商业授权。

Copyright (c) 2026 EasyGame-Vac (Vac)
