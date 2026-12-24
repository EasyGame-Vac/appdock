# 语言包插件（Locale）

语言包插件是**纯数据插件**，为 AppDock 提供额外的界面语言；不需要 `entry`、不会启动外部进程。内置简体中文（`zh-CN`）和 English（`en-US`）随客户端分发，外部语言包可作为插件从插件市场安装，或直接放入本地语言包目录。

> 相关：主题型纯数据插件见 [theme.md](theme.md)，插件总览见 [README.md](README.md)。

## 1. 语言包数据格式

语言包是 UTF-8 JSON 文件，例如 `locales/zh-TW.json`：

```json
{
  "locale": "zh-TW",
  "name": "繁體中文",
  "messages": {
    "设置": "設定",
    "语言": "語言",
    "界面透明度": "介面透明度",
    "{} 个软件": "{} 個軟體"
  }
}
```

| 字段 | 必填 | 说明 |
| --- | --- | --- |
| `locale` | 是 | BCP 47 风格语言标签，如 `zh-TW`、`ja-JP`；主语言 2–3 个字母，子标签 1–8 位字母数字，可用 `-` 或 `_` 分隔 |
| `name` | 否 | 语言显示名（如 `日本語`），省略时显示 locale 代码 |
| `messages` | 是 | `源文或语义 key → 译文` 映射；空字符串 / 空白值视为未填写并被忽略 |

### key 规则

- **中文源文 key**：AppDock 界面默认以中文源文作为翻译键，例如 `"设置"`、`"正在扫描本机软件…"`。外部语言包直接以这些中文源文为 key。
- **语义 key**：如 `settings.language`、`settings.language.system_current`，必须与内置语言表保持一致。
- **占位符**：key / 模板中的 `{}` 占位符在译文中必须保持相同数量与顺序；例如 `"{} 个可用"` 对应 `"{} available"`。
- 未填写或留空的条目按回退链处理：**当前语言 → English（`en-US`）→ 中文源文**。

## 2. 作为插件分发（官方目录 / 插件市场）

插件清单 `plugin.json` 用 `locales` 声明支持的语言标签：

```json
{
  "id": "locale.zh-TW",
  "name": "繁體中文",
  "version": "1.0.0",
  "description": "AppDock 繁體中文介面語言包（純資料插件，不啟動外部程序）",
  "author": "AppDock",
  "apiVersion": 1,
  "locales": ["zh-TW"]
}
```

目录结构：

```text
plugins/locale-zh-tw/
├─ plugin.json
└─ locales/
   └─ zh-TW.json
```

- `locales` 为语言标签数组，最多 16 个、规范化后不可重复；每个声明标签都必须在 `locales/` 下存在有效语言包文件（文件内 `locale` 必须与之匹配）。
- 纯语言包不需要 `entry` / `widgets` / `pages` / `themes`；宿主安装 / 加载时校验语言包 JSON，语言包无效或缺失时会显示明确错误。
- 官方目录 `index.json` 中条目需要额外声明 `"locale": "zh-TW"`，插件市场的「语言包」页据此列出并提供一键安装 / 更新。
- 示例见 `EasyGame-Vac/appdock-plugins` 仓库 `plugins/locale-zh-tw/`。

## 3. 本地语言包与获取更多语言

无需提交插件仓库也可以使用自己的翻译：

1. 打开 **设置 → 外观与桌面 → 语言**；
2. 点击「导出语言包模板」生成 `language-template.json`（`messages` 已预填英文参考，并带 `_template: true`，不会被加载）；
3. 点击「打开语言包目录」进入 `%APPDATA%\AppDock\locales`（开发版为 `%APPDATA%\AppDockDev\locales`）；
4. 复制模板为 `<locale>.json`，填写 `locale` / `name`，删除 `_template` 行，并把需要翻译的英文参考替换为目标语言；
5. 回到设置重新展开语言下拉框，即可自动扫描并选择新语言，无需重启或重新编译。

说明：

- 带 `_template: true` 的文件会被忽略，避免半成品误加载；
- 空译文会被忽略并回退；
- 读取时会兼容 UTF-8 BOM（Windows 记事本常见）；
- 重复 locale 会忽略：内置语言表优先，其次先加载的外部语言包。

插件目录内的 `locales/*.json` 也会在 `i18n` 重新扫描时被加载；普通插件（例如带 UI 的插件）可以附带语言包文件，但插件自身返回的 UI 文案仍由插件按请求中的 `locale` 本地化。

## 4. 插件宿主的 locale 上下文

所有 `render` / `action` / `task` / `mcp` 请求都会附带只读宿主上下文：

```json
{
  "hostVersion": "0.3.1",
  "locale": "zh-TW",
  "themeMode": "dark"
}
```

插件可以读取 `locale` 并用自己的数据选择对应语言文案；不要把界面语言硬编码在入口脚本里。

## 5. 校验与投稿清单

向 `EasyGame-Vac/appdock-plugins` 投稿语言包：

1. 在 `plugins/<name>/` 添加 `plugin.json`（含 `locales` 声明）和 `locales/<locale>.json`；
2. 在 `appdock-plugins.json` 添加集合条目；
3. 在 `index.json` 添加带 `"locale": "..."` 的目录条目（名称 / 版本需与 `plugin.json` 一致）；
4. 运行校验：

```powershell
node scripts/validate.mjs
```

校验会检查：清单字段、语言包文件是否存在、模板字段、非空译文、`{}` 占位符一致性、索引 `locale` 与插件声明一致性。

客户端侧的内置语言表检查：

```powershell
node scripts/validate-i18n.mjs
cargo test -p appdock-i18n
```

## 6. 权限与行为

- 语言包是数据，不执行代码、不需要进程权限。
- 安装 / 更新 / 卸载语言包插件后，重新展开语言下拉框会刷新可选语言；当前选中的语言若对应文件已被移除，会按回退链回到可用语言。
- 语言选择保存为 `settings.ini` 的 `language=`（`system` 表示跟随系统语言）。
