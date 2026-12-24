# AppDock

**像二游启动器一样的 PC 软件站台** —— 用 Rust + [Rune](https://github.com/anomalyco/rune) 写的原生 GPU 渲染桌面客户端。

![AppDock 首页](assets/screenshots/home.png)

| 设置与主题 | 插件管理 |
| --- | --- |
| ![设置](assets/screenshots/settings.png) | ![插件市场](assets/screenshots/plugin-market.png) |

> 当前状态：Windows 10/11 x64 桌面客户端原型，已接入真实本机能力（软件扫描、图标、启动/卸载、winget 更新、系统壁纸、插件、活动中心、签名自动更新）。控制台默认不铺任何软件，由用户按需添加。

## 功能

- **控制台桌面**：网格承载 App、文件夹与小组件；拖动跟手并吸附网格，文件夹与小组件在普通态 / 编辑态都可直接拖右下角热区原地缩放（平时不显示手柄图标，鼠标移入右下角时出现「拖动调整大小」轻量气泡提示；遇其他项或边界自动停在上一个合法尺寸，不挤开其他项），右键/长按菜单，编辑态调整尺寸，支持撤销。默认不自动添加已安装软件，通过「添加」面板或详情页手动添加；桌面网格提供小/中/大三档。支持横向分页：拖到左右边缘热区停留约 0.3 秒翻到相邻页，可从第 1 页直接拖出新页并在松手后保存槽位；分页圆点、拖拽翻页、鼠标滚轮（桌面、底部分页圆点与 Dock 区域均可触发）与触控板双指滑动均可翻页，带平滑横向滑动及页面缩放/明暗过渡；底部分页胶囊平时半透明淡化，鼠标悬停时恢复完整显示。桌面 App 图标名称采用 Windows 桌面风格的白字 + 深色描边/投影，在明暗壁纸上都保持清晰；桌面 App 图标、文件夹卡片与 Dock 图标提供悬停放大上浮 / 强调色光晕 / 按压缩小回落与松手回弹反馈（并遵循系统减少动画偏好）；小组件与系统功能卡片悬停时显示强调色描边、轻微提亮并淡入更深阴影 / 柔光层（悬停不缩放内部控件），按下标题 / 空白、输入框、按钮或系统工具方块时整卡都会轻微回缩并压暗；拖拽松手直接落位并带约 0.12 秒的 0.96→1.0 回弹收尾，非拖拽布局变化保留平滑过渡；普通态单击任意小组件 / 系统功能卡片的标题或空白区会打开宿主统一的二级详情弹窗（内置与外部插件小组件均支持，可继续操作并用关闭按钮 / 遮罩 / Esc 关闭）。文件夹支持任意 n×m 网格尺寸（不超过当前网格行列数），卡片内按自适应网格从左上铺开并在图标下方显示软件名称（极小卡片退化为纯图标预览）；二级文件夹面板提供「直接操作预览图标」全局开关（默认开启，保存为 `console.ini` 的 `folder_direct=`）：开启时桌面卡片里的 App 可直接单击启动或拖出到桌面网格，右键 / 长按图标打开该 App 的操作菜单，文件夹标题 / 空白 / `+N 更多` 仍打开二级面板并支持拖动整个文件夹；关闭后预览图标仅展示，点击卡片打开二级面板；二级文件夹面板内的 App 图标同样支持右键 / 长按打开操作菜单。底部 Dock 是 App 的存放区：把桌面 App（或从文件夹拖出 App）拖到底部投放区即从桌面移入 Dock，右键菜单 / 详情页的「移到 Dock」同样生效，数量不设硬上限（自适应收缩间距和图标，仍放不下时支持横向滚动）；从 Dock 移出会放回桌面空位，同一 App 不会同时出现在桌面和 Dock。
- **一体化顶栏与全屏**：品牌、页面切换、搜索、插件管理/活动中心/全屏/设置入口与窗口控制同排；当前外部插件页（如 Git 项目）返回 `menus` 时，在页面切换器后显示该页专属的顶栏下拉菜单（例如 File / Edit / View / Repository / Branch / Help），其他页面不显示；更新中心入口只位于软件库操作区；设置面板采用左侧分类导航（外观与桌面 / 扫描与运行 / AI 与助手 / 插件 / 关于）+ 右侧独立滚动内容，避免所有设置堆在一条长列表里；打开弹窗时顶栏保持清晰并可操作，遮罩只覆盖顶栏以下内容区；顶栏按钮可直接切换页面或关闭/切换弹窗，标题栏空白区仍可拖动窗口；全屏模式保留全部界面状态，界面元素按窗口尺寸缩放；桌面网格按缩放前的窗口像素计算列数与格宽，保证全屏模式与同分辨率最大化窗口下的小组件尺寸一致。
- **Debug 调试面板**：顶栏 `</>` 图标或 `F12` 打开调试面板，显示版本/构建模式、PID、程序路径、配置目录与重启日志路径；提供「重启 AppDock」按钮：从工作区 `target` 下启动的开发构建会先退出当前进程、自动执行 `cargo build -p appdock-desktop` 编译最新代码再启动新实例（编译失败自动重开旧版本，日志见 `%APPDATA%\\AppDock\\restart.log`），发布版直接重新启动当前程序。
- **软件库与真实管理**：软件库以内置插件页（`core.library`）随客户端提供并参与全局页面注册；扫描注册表、开始菜单与 Store/UWP 应用，读取真实图标；支持筛选搜索、详情页、启动、结束运行、卸载、检查更新、winget 升级与打开安装目录。
- **更新中心与自更新**：winget 软件更新相关功能只属于软件库（列表/详情、更新中心与「自动检查更新」开关），控制台不显示更新角标与更新入口，设置面板不再放置 winget 更新项；更新中心支持队列与进度、停止当前更新并清空队列、取消排队中的单项，退出软件时自动终止 winget 更新进程；AppDock 自身更新保留在设置中，走 Ed25519 签名清单，退出后由 `--apply-update` 换包重启。
- **内置小组件与笔记插件**：本地项目、音乐、系统媒体（Windows SMTC 桥接 QQ 音乐/汽水音乐等）为内置小组件；笔记为官方外部插件 `notes.notes`（源码位于官方插件仓库 [EasyGame-Vac/appdock-plugins](https://github.com/EasyGame-Vac/appdock-plugins) 的 `plugins/notes`，客户端按内置 `preinstall-plugins.json` 列表在后台从 GitHub 预安装，列表只保存插件 ID 与 Git 地址）；每张笔记卡片是独立笔记本，卡片直接显示可编辑笔记列表（每篇固定 3 行高度、超出不展开），点击输入直接修改，拖拽笔记手柄调整顺序，编辑不会改变顺序，支持新建与删除；另提供「单条笔记」组件用于展示一条信息，支持可编辑标题、Markdown 预览与编辑切换，预览支持链接点击、代码语法高亮、图片、脚注与常见内嵌 HTML，编辑态会识别 Markdown（标题/代码块及粗体/斜体/删除线/行内代码/链接），长内容可在卡片内滚动查看，多行输入支持 VS Code 式 `Alt+↑/↓` 移动行、`Alt+Shift+↑/↓` 复制行；旧配置 `widget=notes` 自动迁移为 notes 插件组件并导入旧 `note-*.txt` / 旧单笔记，输入停止后防抖自动保存；系统功能卡片作为可选小组件，仅保留扫描软件、主题、配置目录与项目仓库入口。
- **插件系统**：外部进程插件（stdin/stdout JSON + 声明式 UI），可作为全局页面或控制台小组件；声明式 UI 支持 `dialog` 二级弹窗（插件页面与小组件均支持，由宿主渲染为遮罩 + 居中卡片并派发 `dismissAction` / Esc 关闭）、`select` 下拉框与 `input` 防抖变更 action；外部插件页与软件库共用同一套整页内容区留白、实心哑光圆角面板（含边框 / 裁剪 / 阴影，避免壁纸纹理干扰正文与代码；侧栏使用高不透明度沉着底色）与轻量标题条材质，页面 `topbar` 动作与顶栏下拉菜单也按软件库原生顶栏按钮的尺寸、圆角和表面统一渲染；页面 `menus` 协议支持最多 8 个菜单，每项 `{label, action, args?, disabled?, checked?}` 或 `{separator: true}`，仅当前激活插件页显示，点击菜单项派发对应插件 action，Esc / 点击遮罩 / 切换页面关闭；官方 Git 插件页已按 GitHub Desktop 组织：顶栏菜单收纳仓库/分支/同步命令，页面顶部为三段式仓库/分支/获取条（Current repository 下拉、Current branch 下拉、Fetch origin + 上次获取时间副标题），主体左侧为变更/历史/分支列表与底部提交区、右侧为 diff 查看器；控件支持 `variant: "segment"` 段式外观、`caption` 两行副标题、`growWeight` 弹性权重、`divider` 段间分隔线，布局支持不裁剪下拉浮层的 `surface: "bar"` 顶栏面板；左右栏与文件列表/提交区之间的分隔条支持拖拽调整尺寸（`split` 节点，垂直/水平方向，`View → 重置分栏布局` 可恢复默认）；支持 `plugin.json` 的 `themes` 自定义配色主题（纯主题包可不需要入口进程）；客户端根目录 `preinstall-plugins.json` 声明随客户端预安装的官方插件（当前含 `notes.notes`、`theme.aurora`，仅指向 `appdock-plugins` Git 地址，启动时后台安装）；插件管理采用左侧已安装插件列表 + 右侧详情布局：点击插件查看信息与宿主级设置（启用/禁用、检查更新、卸载、打开目录、重新加载）；「添加插件」通过输入本地目录或 GitHub 地址自动扫描出待添加插件列表（显示未添加/已添加/可更新/来源冲突/无效等状态），本地来源添加到受管插件目录，不记录本地目录；设置中仅保留摘要与入口。
- **AI 接入**：本地 MCP Server 接入 OpenCode（高影响动作走原生确认）；支持查看/启用停用/重载插件，以及通过计划确认安装、更新、卸载插件；插件可在 `plugin.json` 的 `mcpTools` 声明自身 MCP 工具（如笔记插件提供 `list_notes`、`create_note`、`write_note`），宿主动态暴露为 `appdock_plugin_*` 并路由到插件；内置助手「小坞」通过 ACP 启动 `opencode acp`，支持流式回复、权限确认、模型切换与会话恢复；桌面整理支持落位预览（虚线框 + 应用/取消）、页级排序/禁止跨页/锁定项、应用归组为文件夹计划、小组件目录查询与新增组件预览/确认（内置与外部插件组件）、每页紧凑度反馈与按轮次撤销；小坞为无遮罩的毛玻璃可拖动、可缩放浮窗（底色不跟随全局不透明度），拖动标题栏可自由移动、拖动右下角可调整大小并记住位置与尺寸，打开期间仍可继续操作主界面并实时查看操作效果；小坞头部齿轮可打开专属设置面板，开关「整理桌面动画」并可调「整理动画速度」（慢速/标准/快速，也可通过 `layout_tidy_speed` 调整）；开启后整理排序时由小坞头像逐件把移动组件缩小并沿弧线搬到目标落位，减少动效时不播放。
- **活动中心**：统一收拢消息与后台任务（扫描、更新、卸载、自更新、插件任务等），带未读角标、去重、取消与持久化。
- **外观与动效**：浅色/深色主题与多套配色、插件自定义配色主题、界面不透明度、弹窗磨砂模糊、背景来源（系统壁纸 / 纯色背景 / 自定义图片，支持 png/jpg/jpeg/bmp/webp）与背景亮度三档（清亮 / 标准 / 柔和）；背景设置持久化到 `console.ini`；弹窗遮罩与背景模糊在出现首帧即到位，卡片单独播放缩放 / 淡入；统一动效并支持跟随系统「减少动画」。
- **多语言与语言包**：设置 →「外观与桌面」→「语言」下拉框可跟随系统或切换内置简体中文 / English；语言设置里可直接打开语言包目录、导出模板或进入插件市场的「语言包」页一键安装 / 更新。语言包是纯数据 JSON（`locale`、`name`、`messages`），不执行任何代码，可作为纯数据插件（`plugin.json` 声明 `locales` + `locales/<locale>.json`）从官方目录安装，也可放在 `%APPDATA%\AppDock\locales\<locale>.json` 或插件目录 `locales/`；重新展开语言下拉框即可刷新，无需重启。模板已预填英文参考，留空或未翻译条目自动回退到 English / 中文源文，语言选择保存为 `settings.ini` 的 `language=`。
- **系统托盘**：托盘常驻小图标，左键显示/隐藏主窗口，右键菜单提供显示/隐藏窗口与退出；关闭窗口按钮会隐藏到托盘并保持后台运行，从托盘菜单「退出 AppDock」才完全退出进程。
- **面向 Agent 的自检**：内置无头场景（`--scene`），支持截图、元素树导出、脚本回放与动效降级校验。

### 添加一种语言

1. 打开 设置 →「外观与桌面」→「语言」，点击「导出语言包模板」，再点「打开语言包目录」；或点击「获取更多语言」进入插件市场「语言包」页一键安装官方语言包。
2. 把 `language-template.json` 复制为 `<locale>.json`（如 `ja-JP.json`），填写 `locale` 与 `name`，删除 `_template` 行，并把 `messages` 中已预填的英文参考替换为目标语言译文；未替换或留空的条目会回退英文 / 中文源文。
3. 回到设置重新展开语言下拉框，选择新语言即可生效，无需重新编译或重启。
4. 投稿到官方语言包时，在 `appdock-plugins` 仓库的 `plugins/<name>/` 提供 `plugin.json`（声明 `"locales": ["ja-JP"]`，无需 `entry`/`widgets`/`pages`/`themes`）与 `locales/ja-JP.json`，并在 `index.json` 条目中增加 `"locale": "ja-JP"`；`node scripts/validate.mjs` 与 AppDock 的 `node scripts/validate-i18n.mjs` 会校验格式、占位符和语言包文件。
5. 插件作者可在插件目录下提供 `locales/<locale>.json`（格式相同）；插件请求中的 `locale` 字段是当前宿主语言，插件应按需返回对应语言的 UI 文案。

## 技术栈与架构

- **UI 框架**：[Rune](https://github.com/anomalyco/rune)（钉在 `dev` 固定 rev），Rust 1.99.1（`x86_64-pc-windows-msvc`），无 Electron / DOM。
- **组件式分层**：组件是普通 Rust 函数，不持有本地状态；状态集中在 `AppState`，事件只做状态变更。

```
appdock/
├─ apps/desktop/              # 薄壳：AppSpec + poll + on_key + 无头场景
├─ crates/
│  ├─ appdock-core/           # 领域层（不依赖 Rune）：扫描、winget、进程、插件、GitHub、壁纸
│  ├─ appdock-icons/          # 从 exe / dll / ico 提取真实图标
│  ├─ appdock-procs/          # 枚举本机进程
│  └─ appdock-ui/             # 组件层：主题、状态、页面、弹窗与 console 桌面
├─ docs/plugins/              # 插件文档：README + 组件型 / 页面型 / 主题型
├─ docs/plugin-system.md      # 早期 v1 插件协议设计记录
├─ preinstall-plugins.json    # 预安装插件列表（ID + GitHub 插件地址）
├─ scripts/dev.ps1            # Windows 本机构建辅助
└─ Cargo.toml
```

## 快速开始

要求：Windows 10/11 x64、Visual Studio 2022 C++ 生成工具与 Windows SDK；Rust 版本由 `rust-toolchain.toml` 固定为 `1.99.1`（`x86_64-pc-windows-msvc`）。

```powershell
cargo run -p appdock-desktop
cargo test -p appdock-core
cargo test -p appdock-ui
```

找不到 `link.exe` 时可改用脚本（自动定位 MSVC / SDK，缺 SDK 时回退读取 `%USERPROFILE%\.appdock\winsdk`）：

```powershell
.\scripts\dev.ps1 run -p appdock-desktop
.\scripts\dev.ps1 build -p appdock-desktop
```

### 无头快照与场景

```powershell
cargo run -p appdock-desktop -- --scene home --snap target/home.png --size 1440x900
cargo run -p appdock-desktop -- --list-scenes
```

支持 `--tree` 导出元素树、`--script` 脚本回放与 `--prefer reduce-motion`。

## 插件开发

插件文档见 [docs/plugins/README.md](docs/plugins/README.md)（组件型 / 页面型·插件页 / 主题型），早期协议设计记录见 [docs/plugin-system.md](docs/plugin-system.md)，官方示例插件仓库见 [EasyGame-Vac/appdock-plugins](https://github.com/EasyGame-Vac/appdock-plugins)。要点：

- **插件消息**：`render` / `action` 响应可带 `messages`（每次最多 8 条），字段为可选 `key`（去重）、`level`（`info`/`success`/`warn`/`error`）、`title`（必填，≤120 字符）、可选 `body`（≤2000 字符）、可选 `actions`（最多 4 条 `{label, action, args?}`）。
- **流式任务**：`action` 响应可附带 `task: {title, subtitle?, action, args?, cancelable?}`，宿主随后以标准输入启动插件任务，插件逐行输出 NDJSON：`progress` / `log` / `done` / `error`。完成、失败或取消都会生成消息。
- **结构化错误与宿主上下文**：失败响应可带 `error`、`code`、`retryable`、`details`（`task` 的 `error` 事件同样支持），宿主展示为 `[code] error`；所有 `render` / `action` / `task` 请求附带只读 `hostVersion`、`locale`、`themeMode`。核心协议 fixture 位于 `crates/appdock-core/tests/fixtures/plugin-contract/`。
- **顶栏工具栏、菜单与节点**：顶级插件页面可返回单行 `topbar`（row 节点），渲染在顶栏固定入口左侧；也可返回 `menus` 数组（`{key?, title, items: [{label, action, args?, disabled?, checked?} | {separator: true}]}`）在当前插件页激活时显示于页面切换器后；支持 `dialog` 弹窗与 `select` 下拉节点；`button` / `select` 支持 `variant: "segment"`（58 高段式控件）、`caption`（≤32 字符副标题）、`growWeight`（弹性权重 0~10）与 `divider`（左分隔线），布局表面支持 `surface: "bar"`（面板材质但不裁剪下拉浮层）；`split` 节点（`{key, orientation: "vertical"|"horizontal", value, min, max, action?, args?, children: [两个子节点]}`）在两个子区域间渲染可拖拽分隔条：`vertical` 拖拽调整第一个子节点宽度，`horizontal` 拖拽调整第二个子节点高度，拖拽结束携带 `value` 派发 `action` 持久化；另有 `vdivider` 纵向分隔线节点。
- **来源扫描与安装**：添加插件时输入本地目录或 GitHub 地址（`owner/repo`、仓库 URL、`/tree/<ref>/<subdir>`），自动读取 `plugin.json` 或根目录 `appdock-plugins.json` 中的全部插件并加入待添加列表；列表按本机已安装版本显示未添加 / 已添加 / 可更新 / 来源冲突 / 无效。官方来源仍使用 `plugin-index-cache.json` 与 `plugin-sources.json` 记录下载安装来源以便检查更新。GitHub 请求优先遵循 `HTTPS_PROXY` / `HTTP_PROXY` / `ALL_PROXY` 环境变量；未设置时 Windows 自动使用系统代理设置（暂不支持 PAC 自动配置脚本，TUN 模式可直接访问）。
- **自定义主题**：`plugin.json` 声明 `themes` 数组（每套含 `id`、`name`、可选 `description`、`dark` 与 `light` 两套完整调色板；颜色为 `#RRGGBB`，`overlayGain` / `scrimGain` 为 `0..=2`），纯主题包可省略 `entry` / `widgets` / `pages`。启用后在 设置 → 配色主题 中选用，选择保存为 `settings.ini` 的 `plugin_theme=<plugin_id>:<theme_id>`；插件禁用、卸载或主题被移除时回退到内置配色并在设置与 Toast 中提示。完整字段示例见 [EasyGame-Vac/appdock-plugins](https://github.com/EasyGame-Vac/appdock-plugins) 仓库 `plugins/theme-aurora/plugin.json`。
- **添加插件**：插件管理 →「添加插件」，输入本地目录（如 `D:\Self\appdock-plugins`）或 GitHub 地址（`owner/repo`、仓库 URL、`/tree/<ref>/<subdir>`），自动扫描该来源中的全部插件进入待添加列表，并根据本机已安装版本显示未添加 / 已添加 / 可更新 / 来源冲突 / 无效状态；所有输入过的来源（含扫描失败项）都会保存为扫描记录，下次打开时自动重新扫描（不等于登记本地插件目录）。确认添加时本地来源复制到受管目录 `%APPDATA%\AppDock\plugins`，GitHub 来源下载安装并记录来源以便检查更新。也继续支持手动放入 `%APPDATA%\AppDock\plugins` 或设置 `APPDOCK_PLUGIN_DIRS`。

## 当前状态与边界

- 主要面向 **Windows 10/11 x64**，Linux / macOS 未完整验证。
- 卸载与升级调用软件自带卸载程序 / winget，可能触发 UAC；失败原因会在界面中展示。
- 外部插件以当前用户权限执行任意代码，请只安装可信来源。
- 配置保存在 `%APPDATA%\AppDock`（`settings.ini`、`console.ini`、`apps-cache.bin`、`activity.json`、`plugins/` 等）；开发版（debug 构建或 `APPDOCK_CHANNEL=dev`）使用独立的 `%APPDATA%\AppDockDev`、独立单实例 ID 与窗口标题 `· Dev`，可与发布版同时运行，且不启动自更新 / 不执行发布版安装更新助手，避免误装 stable 更新包。可用 `APPDOCK_CHANNEL=stable` 强制以发布版身份运行本地构建。

## Roadmap

- [x] 本机软件扫描、图标、启动 / 结束 / 卸载、winget 更新与打开安装目录
- [x] 单实例、Windows 安装器与 Ed25519 签名自动更新
- [x] 插件系统（页面 + 小组件 + 外部任务 / 消息 + 自定义主题）、插件管理
- [x] 活动中心、系统壁纸与持久化设置
- [ ] 本地后台服务（HTTP + SSE/WS 事件流与 `service.json`）
- [ ] `apps/web`：核心编译到 `wasm32` / WebGPU
- [x] 系统托盘（点击显示/隐藏窗口、右键菜单、退出）
- [ ] 开机自启与启动项管理
- [ ] Linux / macOS 完整适配
- [ ] 插件 / provider：封面来源、更新来源、收藏与自定义分组

## License

AppDock 采用双许可：

- **开源许可**：[GNU Affero General Public License v3.0](LICENSE)（`AGPL-3.0-only`）。分发或通过网络提供修改版本时需公开对应源代码。
- **商业许可**：闭源/专有使用或豁免 AGPL 义务，请联系 GitHub [@EasyGame-Vac](https://github.com/EasyGame-Vac)。

Copyright (c) 2026 EasyGame-Vac (Vac)
