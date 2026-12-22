# AppDock

**像二游启动器一样的 PC 软件站台** —— 用 Rust + [Rune](https://github.com/anomalyco/rune) 写的原生 GPU 渲染桌面客户端。

> 当前状态：Windows 桌面客户端原型，已接入真实本机能力——本机软件扫描、真实图标、启动 / 卸载、winget 检查与更新、系统壁纸、插件系统、活动中心与签名自动更新；控制台桌面默认不铺任何软件，由用户按需手动添加。

![AppDock 首页](assets/screenshots/home.png)

| 设置与主题 | 插件市场 |
| --- | --- |
| ![设置](assets/screenshots/settings.png) | ![插件市场](assets/screenshots/plugin-market.png) |

## 特性

- **一体化顶栏**：自定义标题栏风格，把品牌、全局页面下拉、搜索框、更新中心 / 插件市场 / 活动中心 / 全屏模式 / 设置五个固定入口与窗口控制收进同一行，图标悬停显示按钮说明；控制台页的「编辑桌面 / 添加」、软件库页的「扫描软件」位于固定入口左侧，中间以竖线分隔；搜索框只在软件库页面显示，空白区域可拖动窗口、双击最大化；全应用单行输入框的文字与占位提示均垂直居中显示。
- **控制台桌面**：统一网格承载内置 / 外部插件小组件、App 图标与文件夹；普通态单击 App 直接启动、单击文件夹打开面板（面板内可单击启动，或直接把 App 拖到桌面网格移出文件夹），按住任意桌面项（图标 / 文件夹 / 小组件）移动约 6px（触屏 8px）即可直接拖拽摆放，未超过阈值仍算单击，超过后自动取消单击与长按；小组件内部按钮在阈值内保持原点击操作，文本输入 / 可选中文本保持原手势。**手机桌面式网格摆放**：拖动时图标实时跟手自由移动，蓝色落点框按整数网格槽位显示最终落位；松手只吸附到该网格槽位，不能停在连续坐标或格缝；其他桌面项原位不动、不触发自动整理 / 自动补位，松手后仅移动被拖项（目标格被占用时吸附到最近空闲格）；顺序、尺寸与网格槽位保存到 `console.ini` 的 `slot=`，旧版 `place=` 自由坐标会被忽略。**桌面网格三档标准**：设置 → 外观 →「桌面网格」提供小 / 中 / 大三档全局密度（默认中），单元格、行列数、图标与标题字号、文件夹预览图标、小组件渲染和拖拽吸附一起缩放；App 图标固定占 1×1（不再单项缩放 1/2/3 格），文件夹与小组件仍保留跨格尺寸；切档按当前布局的相对位置换算新槽位，只给撞格 / 越界的项就近找空闲格，不整体整理其他项。**右键 / 长按**任意桌面项打开同一套操作菜单（App：查看详情 / 结束运行 / 打开安装目录 / 固定或取消 Dock / 从桌面移除；文件夹：打开 / 重命名 / 解散；小组件：编辑布局 / 移除）。拖拽排序与合并文件夹在普通态和编辑态都可用；文件夹支持任意 n×m 网格尺寸（1~8 宽 × 1~6 高），编辑态拖拽右下角可分别调整宽高，卡片随实际尺寸呈矩形并采用与小组件相近的较小圆角，卡片内按自适应网格从左上铺开并在图标下方显示软件名称（极小文件夹退化为纯图标预览）；「系统功能」卡片共用同一套自适应网格排版（内容从左上角按可用空间铺开，随卡片尺寸缩放图标与列数）；调整大小、移除、重命名、解散等编辑操作在**编辑态**进行（顶栏「编辑桌面」或小组件菜单「编辑布局」进入；「完成」/ `Esc` / 单击空白退出），底部编辑工具栏仅「添加 / 背景」。**默认不自动铺任何软件**：通过顶栏「添加」面板（小组件 / 应用两页，应用页可搜索并连续添加）、软件详情「添加到桌面」添加；右键桌面空白处打开**桌面功能菜单**（整理桌面 / 添加软件… / 添加小组件… / 更换背景…）。从桌面移除 / 解散文件夹 / 移除小组件可撤销，底部撤销条替代完成类 Toast；Dock 固定项从 App 菜单或详情设置（最多 4 个），不再自动补齐，没有固定项时不占位。
- **内置小部件插件**：控制台的「本地项目 / 笔记 / 音乐 / 系统媒体」分别注册为内置插件（`core.dev-projects` / `core.notes` / `core.music` / `core.media-session`），在宿主进程内用原生 Rust 组件渲染，与外部插件的控制台小组件共用同一套 `DeskItemKind::Plugin` 宿主模型、尺寸约束与持久化配置；设置页的插件列表中以内置插件只读展示。**系统媒体**通过 Windows SMTC（SystemMediaTransportControls）桥接 QQ 音乐 / 汽水音乐等客户端：显示当前曲目、歌手、封面与播放状态，并在客户端暴露能力时提供播放 / 暂停 / 上一首 / 下一首控制（不抓取音频流、不依赖私有接口）。
- **全屏模式（整页大屏展示）**：顶栏全屏按钮、设置页或 `F11` / `Ctrl+Shift+B` 切换无边框全屏；**不是另建启动台面板，而是把 AppDock 现有界面整体全屏展示**——当前控制台 / 软件库 / 插件页面、顶栏、侧边栏、弹窗与桌面编辑等状态全部保留，并复用现有全部交互与快捷键。全屏时禁用顶栏窗口拖拽与双击最大化，避免全屏窗口被拖出屏幕；同时按真实窗口尺寸以 1440×900 为基准整页等比缩放（如 1920×1080 为 1.2×，最高 2.4×），字号、图标、卡片、间距和弹窗一起放大铺满屏幕；`Esc` 在所有弹窗 / 菜单 / 详情层处理完后退出全屏，退出后恢复原窗口状态、当前页面与顶栏窗口拖拽。
- **界面透明度与弹窗模糊**：设置 → 外观主题下的「界面不透明度」滑杆（35%~100%，默认 80%）实时调整顶栏、侧边栏、面板、卡片 / 小组件与弹窗表面背景的透明度，透出壁纸并自动保存到 `settings.ini` 的 `ui_opacity`；背景壁纸本身仍不受主题和透明度影响。打开任意弹窗 / 抽屉 / 面板时，全屏遮罩叠一层 `backdrop_blur` 磨砂模糊并压暗背景，避免背后内容干扰查看；页面切换下拉、桌面右键 / 操作菜单、Toast、AI 助手菜单与插件悬浮提示使用更高不透明的 `floating_bg` + 局部 `backdrop_blur`，不会透出下层文字造成重叠。
- **AI 接入（P0，本地 MCP + OpenCode）**：真实窗口模式下 AppDock 在 `127.0.0.1` 启动本地 MCP Server（Streamable HTTP `/mcp`，随机 Bearer 令牌保存在 `ai-bridge.ini`，优先端口 `47321`）；设置 →「AI 接入（OpenCode）」可一键把 `mcp.servers.appdock` 写入 OpenCode 全局配置（`~/.config/opencode/opencode.json(c)`，`oauth:false`、`protocol:"legacy"`、`codemode:false`），并支持断开/重新检测/开关本地服务。工具覆盖：概况、查软件、软件详情、可更新列表、最近错误、控制台布局、启动软件、打开详情/安装目录、扫描/检查更新、Dock 固定、增删桌面、重命名/解散文件夹、移除小组件、设置壁纸（只读 / 可撤销），以及 `apply_console_order`（桌面顺序调整，默认 `dry_run` 仅预览、应用后可撤销）。高影响动作走「计划 → 原生确认」：`plan_updates` / `plan_uninstall_app` / `plan_stop_app` 只生成带 `plan_id` 的计划，`confirm_plan` 在 AppDock 弹出「来自 OpenCode 的请求」原生确认框（含影响清单与风险说明），用户点击确认后才执行、取消则返回并记录已拒绝，外部 OpenCode 的自动授权无法绕过。工具执行与 UI 共用同一 `AppState` 主线程，不产生影子写入；活动中心标注来源 `OpenCode`。**内置助手「小坞」**：右下角悬浮全身像（Gemini 生成并抠图的 4 帧挥手序列帧 `assets/xiaowu-wave-0..3.png`，拖拽 / 贴边收起态使用 `assets/xiaowu-face.png` 头像图标）——待机时轻微呼吸漂浮，悬停唤醒时整体上浮并播放 4 帧挥手循环，拖拽带方向倾斜、松手回弹，贴近右边缘自动收起成头像图标，悬停图标轻弹展开，位置与收起状态保存到 `assistant-mascot.ini`；点击按需打开原生面板（打开时形象隐藏），内部作为 ACP Client 启动 `opencode acp`（自动探测 `opencode` / `APPDOCK_OPENCODE_BIN` / Rune OpenCode 内置 `opencode-cli.exe`），工作目录隔离在 `%APPDATA%\AppDock\ai-workspace`；支持流式文本、工具调用自动折叠、Markdown 回复渲染、ACP 权限请求（允许一次/始终允许/拒绝）、停止当前请求、新会话、`Enter` 提交、模型切换（`opencode models` 列表）与历史会话（ACP `session/list` 列表、`session/load` 回放消息、最近会话 ID 持久化到 `assistant-session.ini`，重启自动恢复）；不默认常驻、不占控制台首屏。
- **活动中心**：顶栏铃铛入口统一收拢消息提示与后台任务（消息 / 任务双 Tab，未读与运行中角标），宿主拥有 ID、同来源同 key 去重、已读/清理、限额、取消、错误展示与 `%APPDATA%\AppDock\activity.json` 持久化；软件扫描、检查更新、winget 更新队列、软件卸载、AppDock 自更新、插件市场安装/更新检查与插件流式任务自动同步为任务或消息，并在完成、失败或取消时生成通知，不再用右下角 Toast 重复打扰。
- **软件库与真实软件管理**：扫描本机注册表卸载项、开始菜单快捷方式与 Store / UWP 应用；读取真实应用图标，按分类 / 可更新 / 运行中筛选与分页搜索；独立软件详情页支持启动、结束运行、卸载、检查更新、更新、打开安装目录与添加到桌面，运行状态由本机进程检测同步。扫描软件按钮固定在顶栏（扫描中旋转并显示「扫描中…」），软件库内容区不再显示「我的软件 / 数量」大标题和重复扫描按钮，进入页面直接显示软件列表。首次启动 / 重启先同步读取 `apps-cache.bin` 中上次扫描的软件列表与图标，首帧即恢复上次桌面与软件库，后台扫描完成后再无感校正。
- **更新中心与自更新**：winget 检查更新、单项 / 队列更新、实时进度条与本次已更新记录；AppDock 自更新通过 GitHub Releases 上经 Ed25519 签名的更新清单下载校验，退出后由 `--apply-update` 助手换包并重启，支持 Windows 安装器打包。
- **插件系统**：外部进程插件（Node / Python / exe）通过 stdin/stdout JSON 与声明式 UI 协议接入；单个插件选择一种形态——**全局页面**（与内置的「控制台」「软件库」同级，统一在顶栏页面下拉切换，例如示例 Git 项目管理页面）或**控制台小组件**；插件还可在 `render` / `action` 响应中上报活动中心消息，或通过 NDJSON 流式任务上报进度、日志与结果。设置页 / 插件市场支持**官方目录索引发现**（缓存、搜索、标签筛选、apiVersion / 最低 App 版本兼容检查）、**GitHub topic `appdock-plugin` 探索**、**单仓库多插件选择安装**（根目录 `appdock-plugins.json` 集合清单，兼容旧单插件根 `plugin.json`）、直接 GitHub 仓库安装、更新预览与覆盖安装、来源记录、检查更新和卸载（详见下方说明与 [plugin-system.md](docs/plugin-system.md)）。
- **统一动效**：`theme.rs` 集中定义 hover / press / spring / transition 与 Toast 入场 / 退场 token；页面与详情切换轻浮入、居中弹窗缩放上浮、底部面板上滑、下拉菜单展开、列表项淡入、Toast 一次性浮入、关闭/过期下滑淡出、扫描 / 检查 / 读取中的图标旋转或脉冲；控制台桌面项补齐 hover / press 反馈，拖拽 ghost 拿起 / 放下过渡与松手后 200ms 补位，左右切页使用弹簧滑动并叠加当前页放大提亮 / 相邻页缩小压暗过渡，调整大小拖动中只显示尺寸预览徽标，进出编辑态分两拍过渡，增删 / 合并 / 撤销连续过渡；全屏模式沿用同一套动效，仅整页等比缩放。**默认跟随系统「减少动画」**，设置中提供「减少动效」三态（跟随系统 / 减少动效 / 完整动效），减少动效时移除位移、缩放、弹性与 pulse。
- **系统壁纸背景**：全应用根视图显示当前 Windows 桌面壁纸，壁纸与中性遮罩**不随明暗或配色主题变化**；通过底部编辑工具栏「背景」或桌面空白右键功能菜单「更换背景…」打开背景面板，切换「系统壁纸 · 标准（轻微中性遮罩）/ 系统壁纸 · 通透（原始壁纸）/ 纯色背景（使用主题背景色）」与遮罩「柔和 / 清透」，即时预览并保存。
- **设置与持久化**：外观主题（跟随系统 / 浅色 / 深色）、配色主题（Graphite / Ocean / Forest / Amber / Rose / GitHub）、界面不透明度（35%~100%）、动效偏好（跟随系统 / 减少动效 / 完整动效）、自动检查更新、检测运行中的软件、显示 Store / UWP 应用、插件管理、自更新与关于信息；设置、控制台桌面项顺序 / 尺寸 / 网格槽位与网格档位（`grid_size=`）、活动记录、插件配置、更新状态与播放列表保存到 `%APPDATA%\AppDock`。
- **细节**：Toast 只保留直接操作失败、少量异步开始提示与插件声明的短成功反馈；错误提示常驻并可手动关闭，相同内容合并为 ×N，最多同时 3 条，悬停暂停自动消失，关闭 / 过期带退场动效。启动/结束/更新/扫描成功与桌面编辑、背景切换、文件夹/小组件增删等已由界面反馈的状态不再弹 Toast；笔记保存、音乐播放、文件夹名称校验、本地项目操作失败在各自组件内联显示；后台流程结果统一进入活动中心。`Ctrl+K` 切换到软件库并聚焦搜索、`Esc` 关闭弹窗 / 菜单、右键空白处桌面功能菜单、扫描与检查更新的计时反馈、hover / press 视觉反馈；弹窗按可用窗口自适应夹取，标题 / 操作区固定、内容区独立滚动。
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

可用场景见 `--list-scenes`：`home`、`console`、`console-apps`、`console-edit`、`console-picker`、`console-menu`、`console-folder`、`console-modal`、`library`、`detail`、`picker`、`plugin`、`plugin-page`、`plugin-market`、`plugin-explore`、`plugin-github`、`plugin-multi`、`devlogs`、`update`、`drawer`、`search`、`uninstall`、`hero-update`、`settings`、`activity`、`activity-tasks`、`big-picture`、`toast`。也支持 `--tree target/tree.json` 导出元素树、`--script` 回放点击 / 右键 / 输入脚本（按元素 key 或坐标定位）与 `--prefer reduce-motion` 验证动效降级。

### 活动中心与插件消息 / 任务协议

- **活动中心状态**：宿主统一分配消息 / 任务 ID，负责未读、清理、去重（同来源 + 同 `key` 消息 upsert）、限额（200 条消息 / 100 个任务 / 每任务 160 行日志）、任务取消与持久化；启动时上次未结束的任务会标记为「应用退出，任务已中断」。外部任务取消时会 kill 子进程，退出应用前也会取消并短暂等待任务进程结束。
- **插件消息**：`render` / `action` 成功响应可附带 `messages` 数组（每次最多 8 条），条目字段为可选 `key`（字母数字 / 点 / 下划线 / 中划线，用于去重）、`level`（`info` / `success` / `warn` / `error`）、`title`（必填，≤120 字符）、可选 `body`（≤2000 字符）与可选 `actions`（最多 4 条 `{label, action, args?}`；点击时宿主向对应小组件 / 插件页面派发该 `action`）。消息会进入活动中心并增加未读角标；内容未变时重复上报不会把已读消息重新变未读。
- **插件流式任务**：`action` 响应可附带 `task` 对象 `{title, subtitle?, action, args?, cancelable?}`。宿主随后以 stdin 传入 `{"method":"task","taskId":…,"pluginId":…,"action":…,"args":…,"state":…}` 启动插件，插件在 stdout 逐行输出 NDJSON（每行一个对象）：`{"event":"progress","progress":0.5,"message":"…"}`、`{"event":"log","text":"…"}`，结束时输出 `{"event":"done","message":"…","toast":"…"}` 或 `{"event":"error","error":"…"}`。宿主实时更新任务进度、状态与日志（任务面板显示最近日志），完成 / 失败 / 取消都会生成消息；非法 JSON、未知事件、非零退出、超时（600 秒）都会以失败状态与原始错误可见。示例见 `examples/plugins/demo`（「发消息」「导出」按钮）。
- **插件页面顶栏工具栏**：顶级插件页面的 `render` / `action` 响应可附带可选 `topbar` 字段（必须是单行 `row` 节点，使用同一套声明式 UI 节点与 action 派发）；宿主将其渲染在顶栏固定入口左侧，并用竖线与右侧固定入口分隔，与「控制台」的编辑桌面 / 添加小部件动态入口同一区域逻辑。`action` 同时返回 `ui` 但未带 `topbar` 时会清空旧工具栏；未返回 `topbar` 的旧插件不受影响，继续在页面内部自行渲染标题栏。声明式 UI 除 `dialog` 弹窗（宿主渲染遮罩、标题栏、关闭按钮与 Esc / 点击遮罩关闭）外还支持 `select` 下拉选择节点：收起为单行选择器，展开为浮动选项列表（支持选项徽标、图标、禁用，选择后带 `value` 与选项参数派发 action，点击外部关闭）。示例 `git` 插件左上角用 `select` 仓库下拉框替代原仓库列表（显示当前仓库与改动数），顶栏仅保留「拉取 / 推送」，仓库操作固定在下方，添加仓库与移除确认使用 `dialog` 弹窗。

### 插件发现与多插件仓库

- **单仓库多插件**：仓库根目录放 `appdock-plugins.json`（`{"schemaVersion":1,"plugins":[{"path":"plugins/demo","name":"…","description":"…"}]}`），每个 `path` 下是独立 `plugin.json`；安装时先列出仓库内全部可加载插件，再选择预览并安装。没有集合清单时兼容根目录 `plugin.json` 单插件仓库。
- **官方目录**：默认索引 `https://raw.githubusercontent.com/EasyGame-Vac/appdock-plugins/main/index.json`（`APPDOCK_PLUGIN_INDEX_URL` 可指向其他 URL / 本地文件）；条目支持 `id/name/version/description/author/repo/ref/subdir/icon/apiVersion/minAppVersion/tags`，同一仓库可用多个条目（不同 `subdir`）收录。客户端缓存到 `%APPDATA%\AppDock\plugin-index-cache.json`，过期自动刷新，刷新失败保留缓存列表并显示错误；支持本地搜索、标签筛选与不兼容原因提示。
- **GitHub 探索**：搜索带 GitHub topic `appdock-plugin` 的公开仓库（GitHub Search API，未审核；结果缓存 30 分钟），对每个仓库读取集合清单/根 `plugin.json` 后可展开查看插件并预览安装。插件作者添加该 topic 与合法清单即可被自动发现。
- **官方目录仓库**：[EasyGame-Vac/appdock-plugins](https://github.com/EasyGame-Vac/appdock-plugins) 同时托管官方 `index.json`、`schema/index.schema.json`、`scripts/validate.mjs` 与自营示例插件 `plugins/demo`、`plugins/git`，通过 GitHub Actions 校验清单与索引一致性。

## 当前状态与边界

- 主要面向 **Windows 10/11 x64**：本机软件扫描、真实图标提取、运行中进程检测与图标 / 壁纸读取目前依赖 Windows API（`appdock-icons` / `appdock-procs`）；Linux / macOS 未完整验证。
- 软件列表、图标、启动、结束运行、卸载、检查更新与 winget 升级均作用于真实本机；卸载与升级由软件自带卸载程序 / winget 执行，可能触发 UAC 并受网络与 winget 输出影响。升级失败会在更新中心 / 详情页展示原因，并保留一条可手动关闭的错误 Toast；卸载结果与重新扫描详情记录在活动中心。
- 默认控制台桌面只包含本地项目、笔记、音乐、系统媒体等内置小组件，**不会自动添加已安装软件**；「系统功能」卡片已降级为可选小组件（在「添加 → 小组件」手动添加，旧配置中已有的保留）。桌面 App 只能通过用户手动添加（顶栏「添加 → 应用」搜索添加、详情页“添加到桌面”）；Dock 固定项从 App 右键菜单或详情页设置。
- 配置保存在 `%APPDATA%\AppDock`（`settings.ini`、`console.ini`、`apps-cache.bin`、`activity.json`、`plugins.ini`、`plugin-sources.json`、`plugins/`、`music-playlist.txt` 等）；桌面 App 列表、文件夹、小组件与外观设置重启后保留。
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
