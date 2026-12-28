# AppDock

**面向 Windows 的原生桌面软件启动器与插件化工作台** —— 用 Rust + [Rune](https://github.com/anomalyco/rune) 编写，原生 GPU 渲染，不依赖 Electron / DOM。

![AppDock 控制台](assets/screenshots/home.png)

| 设置与外观 | 插件管理与语言包 |
| --- | --- |
| ![设置](assets/screenshots/settings.png) | ![插件管理](assets/screenshots/plugin-market.png) |

> 当前状态：Windows 10/11 x64 桌面客户端。已接入真实本机软件扫描、图标、启动 / 卸载、winget 更新、系统托盘、签名自动更新、插件市场、主题、多语言与 AI 助手；控制台默认不铺任何软件，由用户按需添加。最新安装包见 GitHub Releases。

## 核心能力

添加软件时优先使用当前桌面页的第一个空格。当前页已满时，先从下一页向后查找，再从第一页开始检查前面的页面；所有页面都满时才新建一页。

- **本机软件启动与管理**：扫描注册表、开始菜单与 Store / UWP 应用，读取真实图标；支持筛选搜索、详情页、启动、结束运行、卸载、winget 更新与打开安装目录。更新中心支持队列、进度、停止、取消排队项与退出时清理更新进程。
- **控制台桌面**：网格承载 App、文件夹与小组件；支持拖动吸附、原地缩放、右键 / 长按菜单、编辑态整理、撤销、多页横向翻页与 Dock。文件夹和 Dock 可直接操作图标；桌面整理支持小坞逐件搬运动画，速度可调。背景支持系统壁纸、纯色与自定义图片（png / jpg / jpeg / bmp / webp）。
- **独立桌面（实验性）**：在「设置 → 扫描与运行」逐屏开启，共享控制台布局。用按钮、滚轮或触控板分别翻页，点击文件夹查看成员，点击应用启动。「桌面文件」通过资源管理器打开 Windows 桌面。组件仅展示，编辑仍在主窗口完成。使用右上角或设置逐屏关闭，托盘菜单可全部关闭。
  - 窗口不主动获取键盘焦点，保留 Windows 任务栏。AppDock 定期检查自身窗口与 Explorer 桌面的层级；连续六次检查失败会请求关闭受影响的窗口，并在活动中心报告。显示器断开、工作区或缩放变化时，受影响的窗口会关闭，需重新开启。未接管 Win+D 或替换 Explorer。
- **显示方式**：在「设置 → 桌面 → 显示方式」选择「应用窗口」「桌面小窗」或「铺满工作区」，并可为桌面小窗 / 铺满工作区选择目标屏幕；可单独设置预览模式是否显示固定应用栏与小坞。所选模式、目标屏幕与开关会写入设置，下次启动自动恢复。铺满工作区会挂载到目标显示器对应的 Explorer 桌面宿主（工作区范围），按 Win+D 显示桌面时仍保留 AppDock 界面，同时保留 Windows 原生任务栏；桌面小窗复用普通置底窗口，按 Win+D 会随普通窗口让出桌面。两种预览都不改写资源管理器 Shell、桌面图标或任务栏。按 F11 或点击顶栏退出；Esc 会先关闭弹层、退出编辑。桌面编辑仍保存到共享布局。
- **桌面工作台小组件**：内置本地项目（devctl）、音乐、Windows SMTC 系统媒体与系统功能卡；官方插件提供多笔记 / 单条 Markdown 笔记、极光主题、本地项目等扩展。官方插件按 `preinstall-plugins.json` 在后台预安装。
- **插件化扩展**：外部进程插件通过 stdin/stdout JSON 交互，使用声明式 UI 提供插件页或桌面小组件；支持任务流、结构化错误、插件级 `mcpTools`、页面 `topbar` / `menus`、可拖拽分栏 `split` / `vdivider` 等；应用启动后在后台预热已启用外部插件页，减少首次进入等待。官方 Git 项目插件页全面对齐 GitHub Desktop：三段式仓库/分支/获取条、下划线 Changes / History 标签、Filter 筛选、全选变更文件行、右侧状态徽标、带行号 diff 查看器与头像/选项按钮提交区，`button` / `select` 支持 `segment` / `row` / `tab` 外观与 `caption` / `growWeight` / `divider`，布局支持 `bar` / `selected` / `ok-tint` / `danger-tint` 表面；插件清单支持 `minAppVersion`，安装 / 更新 / 预安装统一按 `apiVersion` 与最低宿主版本校验兼容性并提示升级。纯数据插件可提供主题（`themes`）或语言包（`locales`），不启动外部进程。插件管理支持从本地目录 / GitHub 扫描、安装、更新、禁用、卸载与重新加载，其中的「语言包」页提供一键安装 / 更新。
- **AI 与自动化**：内置本地 MCP Server 接入 OpenCode，高影响动作通过计划确认与原生确认；插件可通过 `mcpTools` 动态暴露 `appdock_plugin_*` 工具。内置助手「小坞」通过 ACP 启动 `opencode acp`，支持流式回复、权限确认、模型切换、会话恢复，并可作为无遮罩可拖动 / 可缩放浮窗使用。
- **外观、多语言与工程能力**：浅色 / 深色主题与多套配色、插件主题、界面不透明度、弹窗磨砂、统一动效及「减少动画」偏好；内置简体中文 / English，支持外部语言包与模板导出；系统托盘常驻；Windows 安装器与 Ed25519 签名自动更新；发布版 / 开发版拥有独立单实例 ID、数据目录与更新隔离；内置无头场景用于截图、元素树与动效校验。

## 快速开始

Windows 开发版实验入口：双屏扩展模式下，启动前设置 `APPDOCK_DEV_SECONDARY_DESKTOP=1`，将完整控制台嵌入唯一副屏的 Explorer 桌面。可用 `APPDOCK_DEV_DESKTOP_PAGE=3` 指定启动页（从 1 开始）。按 F11 或点顶栏退出按钮会关闭开发版。依赖 Explorer 的窗口结构，副屏移除或切为主屏时退出，不适用于发布版。

副屏控制台铺满 Windows 可用工作区，保留系统任务栏和原有自动隐藏设置。此模式不启动任务栏守护进程，不改写工作区，旧版紧凑栏和边缘唤出选项不再生效。工作区变化时开发版会退出，重新启动后按新范围显示。

副屏桌面的「添加」面板使用独立窗口，打开后聚焦搜索框，可用 Esc 关闭。开发调试时设置 `APPDOCK_DEV_OPEN_PICKER=1` 可在副屏桌面启动后直接打开面板。

桌面、文件夹和底部栏的应用图标使用同一套图标外壳、状态角标与交互：单击返回最近使用的窗口，最小化时尝试还原；没有识别到窗口时调用应用的启动入口。右键或长按在图标旁打开操作菜单，可按标题选择窗口。最近使用顺序只在本次运行中记录，尚无记录时按窗口层级选择。部分托盘、打包应用或多实例启动器可能无法准确匹配窗口。「设置 → 底部栏」可开关拖动排序和显示未固定的运行中应用。拖动固定图标可排序，松手保存。桌面大图标栏支持拖回当前页空格。

要求：Windows 10/11 x64、Visual Studio 2022 C++ 生成工具与 Windows SDK；Rust 版本由 `rust-toolchain.toml` 固定为 `1.99.1`（`x86_64-pc-windows-msvc`）。

```powershell
cargo run -p appdock-desktop
cargo test -p appdock-i18n -p appdock-core -p appdock-ui
node scripts/validate-i18n.mjs
```

找不到 `link.exe` 时可改用 `scripts/dev.ps1`（自动定位 MSVC / SDK，缺 SDK 时回退读取 `%USERPROFILE%\.appdock\winsdk`）：

```powershell
.\scripts\dev.ps1 run -p appdock-desktop
.\scripts\dev.ps1 build -p appdock-desktop
```

无头快照与场景：

```powershell
cargo run -p appdock-desktop -- --scene home --snap target/home.png --size 1440x900
cargo run -p appdock-desktop -- --list-scenes
```

支持 `--tree` 导出元素树、`--script` 脚本回放与 `--prefer reduce-motion`。

## 文档

| 文档 | 内容 |
| --- | --- |
| [docs/README.md](docs/README.md) | 文档总目录与阅读路径 |
| [docs/user-guide.md](docs/user-guide.md) | 安装、更新、界面功能、设置、数据目录与排障 |
| [docs/development.md](docs/development.md) | 本地开发、通道隔离、调试面板、无头场景与发布流程 |
| [docs/plugins/README.md](docs/plugins/README.md) | 插件开发总览与声明式 UI 协议 |
| [docs/plugins/widget.md](docs/plugins/widget.md) / [page.md](docs/plugins/page.md) / [theme.md](docs/plugins/theme.md) / [locale.md](docs/plugins/locale.md) | 小组件 / 插件页 / 主题 / 语言包 |
| [docs/plugin-system.md](docs/plugin-system.md) | 早期 v1 插件协议设计记录（历史参考） |
| [CHANGELOG.md](CHANGELOG.md) | 版本变更记录 |

官方示例插件仓库：[EasyGame-Vac/appdock-plugins](https://github.com/EasyGame-Vac/appdock-plugins)。

## 当前边界

- 主要面向 **Windows 10/11 x64**，Linux / macOS 尚未完整适配。
- 卸载与升级可能调用软件自带卸载程序 / winget 并触发 UAC；失败原因会在界面展示。
- 外部插件以当前用户权限执行任意代码，请只安装可信来源；纯数据主题包 / 语言包不启动外部进程。
- 发布版配置保存在 `%APPDATA%\AppDock`，本地更新状态在 `%LOCALAPPDATA%\AppDock`；开发版使用独立的 `%APPDATA%\AppDockDev`、`%LOCALAPPDATA%\AppDockDev`、独立单实例 ID 和 `· Dev` 窗口标题，可与发布版同时运行；开发版不启用自更新，也不执行发布版安装 / 更新助手。
- 可用 `APPDOCK_CHANNEL=dev|stable` 显式覆盖通道身份；用 `APPDOCK_PLUGIN_DIRS` / `APPDOCK_PLUGIN_DATA_DIR` 覆盖插件目录。

## Roadmap

- [x] 本机软件扫描、图标、启动 / 结束 / 卸载、winget 更新与打开安装目录
- [x] 单实例、Windows 安装器与 Ed25519 签名自动更新
- [x] 插件系统（页面 + 小组件 + 任务 / 消息 + 主题 + 语言包 + MCP 工具）、插件管理与插件市场
- [x] 活动中心、系统壁纸、主题 / 动效与持久化设置
- [x] 多语言、语言包市场与服务端校验；发布版 / 开发版通道隔离
- [x] 桌面整理动画与小坞逐件搬运反馈
- [ ] 本地后台服务（HTTP + SSE/WS 事件流与 `service.json`）
- [ ] `apps/web`：核心编译到 `wasm32` / WebGPU
- [ ] 开机自启与启动项管理
- [ ] Linux / macOS 完整适配
- [ ] 插件 / provider：封面来源、更新来源、收藏与自定义分组

## License

AppDock 采用双许可：

- **开源许可**：[GNU Affero General Public License v3.0](LICENSE)（`AGPL-3.0-only`）。分发或通过网络提供修改版本时需公开对应源代码。
- **商业许可**：闭源 / 专有使用或豁免 AGPL 义务，请联系 GitHub [@EasyGame-Vac](https://github.com/EasyGame-Vac)。

Copyright (c) 2026 EasyGame-Vac (Vac)
