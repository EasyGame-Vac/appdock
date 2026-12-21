# AppDock

**像二游启动器一样的 PC 软件站台** —— 用 Rust + [Rune](https://github.com/anomalyco/rune) 写的原生 GPU 渲染桌面客户端。

> 早期原型：目前使用 14 个示例应用的模拟数据，用来验证界面、交互与客户端架构；真实的本地扫描 / 启动 / 更新 / 卸载还没接入（见 [Roadmap](#roadmap)）。

![AppDock 首页](assets/screenshots/home.png)

| 有可用更新 | 更新中心 |
| --- | --- |
| ![有可用更新](assets/screenshots/update.png) | ![更新中心](assets/screenshots/update-center.png) |

## 特性

- **站台式 Hero**：当前选中应用的大幅主视觉，随应用切换强调色；每个应用拥有独立的程序化封面（渐变、光环、网格、黑胶、音频条、积木等 14 套图案，纯 Rune 绘制，不依赖位图）。
- **软件库卡片墙**：分类计数、可更新 / 运行中筛选、搜索、卡片状态徽标与快捷操作。
- **启动器式主按钮**：`启动` → `启动中…` → `运行中 / 结束运行`；有更新时变为 `更新`（并带进度填充），同时提供 `直接启动`。
- **更新中心抽屉**：单个更新 / 全部更新 / 检查更新、实时进度条、本次已更新记录、空状态。
- **卸载确认弹窗**：演示移除示例条目、自动重选下一个软件并刷新统计。
- **细节**：Toast 通知、`Ctrl+K` 切换到软件库并聚焦搜索、`Esc` 关闭弹窗 / 抽屉、扫描与检查更新的计时反馈、hover / press 视觉反馈。
- **系统壁纸背景**：全应用背景读取当前 Windows 桌面壁纸，叠加随主题变化的遮罩保证可读性；编辑桌面时可切换「系统壁纸 · 标准 / 系统壁纸 · 通透 / 纯色背景」与遮罩强度。
- **面向 Agent 的自检**：内置 8 个无头场景（`--scene`），支持 `--snap` 截图、`--tree` 元素树、`--script` 脚本回放。
- **插件系统**：外部进程插件（Node / Python / exe）通过 stdin/stdout JSON 与声明式 UI 协议接入；单个插件选择一种形态——**全局页面**（与内置的「控制台」「软件库」同级，统一在左上角下拉切换，例如示例 Git 项目管理页面）或**控制台小组件**，详见 [plugin-system.md](docs/plugin-system.md)。

## 技术栈与架构

- **UI 框架**：[Rune](https://github.com/anomalyco/rune)（`anomalyco/rune`，钉在 `dev` 的固定 rev），Rust 1.99.1。
- **客户端思路**：借鉴 OpenCode 最新客户端（Rune）——原生 Rust、无 Electron / DOM / 启动期 Chromium，同一套组件代码为以后编译到 `wasm32` / WebGPU 网页版留好余地。
- **组件式分层**：组件是普通的 Rust 函数 `fn(&AppState, ...) -> El`，不持有本地状态；状态统一在 `AppState`（领域状态 `Dock` + 搜索框 `TextEdit`），事件只做状态变更，Rune 负责重算视图与保留 key 状态。

```
appdock/
├─ apps/desktop/              # 薄壳：AppSpec + poll（计时器/更新进度）+ on_key + 无头场景
├─ crates/
│  ├─ appdock-core/           # 领域层（不依赖 Rune）
│  │  ├─ data.rs              # 示例软件目录、色板、分类、封面配置
│  │  └─ dock.rs              # Dock 状态、动作、tick()、单元测试
│  └─ appdock-ui/             # 组件层
│     ├─ theme.rs             # 颜色 / 字号 / 字重 token
│     ├─ icons.rs             # SVG 图标目录（Rune 静态 Icon）
│     ├─ plugins.rs           # 插件宿主状态机（组件 + 顶级页面）
│     ├─ components/plugin_page.rs # 顶级插件页面渲染器
│     ├─ art.rs               # 程序化封面与图标块
│     └─ components/
│        ├─ topbar.rs         # 左上角全局页面下拉（含设置入口）
│        ├─ sidebar.rs        # 分类、筛选、存储占用、扫描状态
│        ├─ hero.rs           # 站台式主视觉与主操作
│        ├─ library.rs        # 软件库标题、卡片网格、空状态
│        ├─ drawer.rs         # 更新中心抽屉
│        ├─ modal.rs          # 卸载确认弹窗
│        ├─ toasts.rs         # 右下角 Toast
│        ├─ common.rs         # 公共小组件
│        └─ mod.rs            # 根视图组合
├─ design/mockup.html         # 最初的网页设计稿（本地 HTML 原型）
├─ scripts/dev.ps1            # Windows 本机构建辅助（自动定位 MSVC / SDK 库）
└─ Cargo.toml                 # workspace
```

## 快速开始

要求：Windows 10/11 x64（Linux / macOS 理论可用但未验证）、Visual Studio 2022 的 C++ 生成工具与 Windows SDK，Rust 版本会由 `rust-toolchain.toml` 自动选定为 `1.99.1`。

```powershell
# 运行桌面客户端
cargo run -p appdock-desktop

# 运行核心层单元测试
cargo test -p appdock-core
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

可用场景：`update`、`updating`、`running`、`drawer`、`all-updated`、`uninstall`、`search`、`toast`。也支持 `--tree target/tree.json` 导出元素树、`--script` 回放点击脚本（`tap` 事件可按元素 key 定位）。

## 当前状态与边界

- 所有软件名称、版本、路径、更新大小与更新日志都是示例数据；`启动`、`更新`、`卸载`、`扫描` 都是纯前端模拟，不会真实影响系统。
- 更新进度、扫描、启动、检查更新与 Toast 过期由 `poll` 内的时钟推进（无头模式下是虚拟时钟）。
- 尚无本地服务、真实图标提取或持久化设置。

## Roadmap

- [ ] 本地后台服务（对齐 OpenCode 的共享服务思路）：扫描开始菜单 / 注册表 / Store / winget，提供 HTTP + SSE/WS 事件流与 `service.json` 发现
- [ ] 真实启动、卸载、检查更新（winget）与安装路径打开
- [ ] 真实应用图标提取、本地封面缓存、收藏与自定义分组
- [ ] `apps/web`：同一套核心编译到 `wasm32` / WebGPU
- [ ] 托盘、单实例、开机自启与自动更新
- [ ] 插件 / provider：封面来源、更新来源

## License

AppDock 采用双许可：

- **开源许可**：[GNU Affero General Public License v3.0](LICENSE)（SPDX：`AGPL-3.0-only`）。可以自由使用、修改和分发；如果分发 AppDock 或其修改版本，或通过网络向用户提供修改版本，需要按 AGPL-3.0 公开对应源代码。
- **商业许可**：如需在闭源/专有产品中使用，或希望豁免 AGPL-3.0 的开源义务，请通过 GitHub [@EasyGame-Vac](https://github.com/EasyGame-Vac) 联系作者获取商业授权。

Copyright (c) 2026 EasyGame-Vac (Vac)
