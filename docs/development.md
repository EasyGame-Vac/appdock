# 开发与发布指南

本文面向 AppDock 客户端、插件协议与文档贡献者。用户使用说明见 [user-guide.md](user-guide.md)。

## 1. 环境要求

- Windows 10 / 11 x64。
- Visual Studio 2022 C++ 生成工具与 Windows SDK；缺少 SDK 时 `scripts/dev.ps1` 会回退读取 `%USERPROFILE%\.appdock\winsdk`。
- Rust 版本由 `rust-toolchain.toml` 固定为 `1.99.1`（`x86_64-pc-windows-msvc`）。
- Node.js 20+：用于运行 i18n 校验脚本与插件仓库 `validate.mjs`。

## 2. 常用命令

```powershell
# 运行开发版（默认 dev 通道）
cargo run -p appdock-desktop

# 全工作区检查与测试
cargo check --workspace --all-targets
cargo test -p appdock-i18n -p appdock-core -p appdock-ui

# 语言表校验
node scripts/validate-i18n.mjs

# 找不到 link.exe 时使用辅助脚本定位 MSVC / SDK
.\scripts\dev.ps1 run -p appdock-desktop
.\scripts\dev.ps1 build -p appdock-desktop
```

## 3. 通道与数据目录隔离

通道定义在 [crates/appdock-core/src/profile.rs](../crates/appdock-core/src/profile.rs)：

- `debug` 构建默认 `dev`；`release` 构建默认 `stable`；可用 `APPDOCK_CHANNEL=dev|stable` 覆盖。
- 发布版：App ID `com.easygame.appdock`，名称 `AppDock`，数据目录 `%APPDATA%\AppDock` / `%LOCALAPPDATA%\AppDock`。
- 开发版：App ID `com.easygame.appdock.dev`，名称 `AppDock Dev`，数据目录 `%APPDATA%\AppDockDev` / `%LOCALAPPDATA%\AppDockDev`。
- 单实例锁、系统通知、托盘身份、窗口标题（开发版带 `· Dev`）、窗口 / 任务栏 / 托盘图标（开发版使用 `assets/icon-dev.png`，exe 资源用 `assets/icon-dev.ico`，带橙色 `DEV` 角标）均按通道区分。
- 开发版不启动自更新（`AppUpdater::start` 直接返回 `None`），设置中状态为不可用；`windows_update_hooks` 在开发版直接返回，不执行 `--apply-update` / `--install-windows` 等发布版钩子。
- Debug 面板、`F12` 与顶栏 `</>` 入口只在开发版可用。
- Release 与 Debug 构建统一使用 Windows GUI 子系统，不弹出 CMD / conhost 窗口；开发版通过独立窗口标题、托盘名称、DEV 角标图标和配置目录与发布版区分。

## 4. 调试面板与无头场景

### Debug 面板（仅开发版）

开发版可按 `F12` 或顶栏 `</>` 打开 Debug 面板，显示版本、通道、构建模式、PID、程序路径、配置目录与重启日志路径。提供：

- 「重新构建并重启 AppDock」：从工作区 `target` 启动的开发构建会退出当前进程，后台执行 `cargo build -p appdock-desktop` 后启动新实例；编译失败自动回退旧版本，日志写 `restart.log`。发布版构建没有该面板。
- 「测试整理桌面动画」：反转桌面项顺序并播放一次整理动画（不写配置，可撤销）。
- 「打开配置目录」。

### 安全重启开发版

修改代码后重启查看效果时，只重启工作区开发版，不要按进程名批量结束 AppDock（发布版与开发版可执行文件同名，`Stop-Process -Name appdock-desktop` / `taskkill /IM appdock-desktop.exe` 会误杀正在运行的发布版）：

```powershell
.\scripts\dev-restart.ps1
```

脚本只匹配 `Win32_Process.ExecutablePath` 等于工作区 `target\debug\appdock-desktop.exe` 的进程，构建并重启开发版；不会影响 `%LOCALAPPDATA%\Programs\AppDock\appdock-desktop.exe` 发布版。相关约束同时写在仓库根目录 [AGENTS.md](../AGENTS.md) 中，供后续 AI / 自动化会话遵守。

### 无头验证

```powershell
cargo run -p appdock-desktop -- --scene home --snap target/home.png --size 1440x900
cargo run -p appdock-desktop -- --list-scenes
```

- 支持 `--tree` 导出元素树、`--script` 脚本回放、`--prefer reduce-motion`。
- 常用场景：`home`、`console`、`library`、`settings`、`settings-language`、`plugin`、`plugin-page`、`plugin-market`、`plugin-locales`、`plugin-github`、`activity`、`toast` 等，完整列表见 `--list-scenes`。

## 5. 发布流程

1. 修改工作区版本（[Cargo.toml](../Cargo.toml) 的 `[workspace.package] version`），运行 `cargo check` 让 `Cargo.lock` 同步版本。
2. 提交并推送 `main`。
3. 创建并推送 tag `vX.Y.Z`（Release workflow 也支持 `workflow_dispatch` 输入版本，但该版本必须与 `Cargo.toml` 一致）。
4. GitHub Actions [.github/workflows/release.yml](../.github/workflows/release.yml) 自动执行：
   - 克隆固定 rev 的 Rune 并构建 `rune` CLI 与 `rune-update-sign`；
   - `rune bundle -p appdock-desktop --format win-zip,win-setup --version <version>` 生成便携 zip、Windows setup 安装器与 bundle 回执；
   - 用 `RUNE_UPDATE_SIGNING_KEY` 签名 stable 通道的 `latest.json`；
   - 创建 / 更新 GitHub Release 并上传所有产物。
5. 本地验证安装包：

```powershell
# 下载 release 资源后校验 sha256 与 latest.json 一致
.\appdock-desktop-windows-x86_64-setup.exe --quiet --no-launch

# 验证安装版本与 PE 子系统（2=GUI）
& "$env:LOCALAPPDATA\Programs\AppDock\appdock-desktop.exe" --version
```

6. Release 构建的发布版通过设置中的 AppDock 自身更新检查并安装新版本；开发版不会拉取 stable 更新。若只是官方插件 / 语言包更新，通常无需发客户端版本，可直接更新 `EasyGame-Vac/appdock-plugins` 的索引与清单。

## 6. CI 校验

- [.github/workflows/validate-i18n.yml](../.github/workflows/validate-i18n.yml)：在 push main 与 PR 时运行 `node scripts/validate-i18n.mjs` 和 `cargo test -p appdock-i18n`。
- [scripts/validate-i18n.mjs](../scripts/validate-i18n.mjs) 校验内置语言表文件名 / locale、非空译文、占位符一致性、语义 key 对齐。
- 插件仓库 `appdock-plugins` 的 `scripts/validate.mjs` 校验官方目录、自营插件清单、主题与语言包文件、索引字段一致性（由其自身 CI 工作流运行）。
- 修改插件协议时，同时更新 `docs/plugins/` 与 `crates/appdock-core/tests/fixtures/plugin-contract/` / 契约测试。

## 7. 代码结构

```text
appdock/
├─ apps/desktop/                 薄壳：AppSpec、poll、on_key、托盘、无头场景、安装/更新钩子
├─ crates/
│  ├─ appdock-core/              领域层（不依赖 Rune）：扫描、winget、进程、插件协议、GitHub、壁纸、通道 profile
│  ├─ appdock-icons/             从 exe / dll / ico 提取真实图标
│  ├─ appdock-procs/             枚举本机进程
│  ├─ appdock-media/             系统媒体会话（Windows SMTC）
│  ├─ appdock-i18n/              多语言运行时、内置语言表、语言包加载与模板导出
│  └─ appdock-ui/                组件层：主题、AppState、页面、弹窗、控制台与插件 UI
├─ docs/                         用户 / 开发文档与设计规范
├─ assets/                       图标、截图与整理动画帧资源
├─ scripts/                      dev.ps1 与 validate-i18n.mjs
├─ preinstall-plugins.json       官方预安装插件列表（ID + GitHub 地址）
├─ .github/workflows/            Release 与 i18n 校验工作流
└─ Cargo.toml
```

## 8. 新增文案与多语言

- UI 静态中文源文请继续通过 `crate::i18n::text(...)`（组件）或 `appdock_i18n::tr(...)` / `trf(...)`（动态模板）输出，英文翻译补到 [crates/appdock-i18n/locales/en-US.json](../crates/appdock-i18n/locales/en-US.json)。
- 语义 key 必须在 `zh-CN.json` 与 `en-US.json` 同时存在，占位符保持一致；修改语言表后运行 `node scripts/validate-i18n.mjs`。
- 外部语言包格式与投稿流程见 [plugins/locale.md](plugins/locale.md)。
