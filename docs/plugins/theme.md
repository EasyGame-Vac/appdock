# 主题型插件（Theme）

主题型插件通过 `plugin.json` 声明自定义配色方案，为 AppDock 提供额外的深色 / 浅色主题。**纯主题包是纯数据插件，不需要入口进程**；主题也可以和页面型 / 组件型插件共存于同一个清单，但声明了 UI 的插件仍必须提供 `entry`。

> 与组件 / 页面的关系：主题插件只改变宿主配色主题，不提供桌面卡片或独立页面。

## 1. 清单（`plugin.json`）

纯主题包可以省略 `entry`、`widgets`、`pages`：

```json
{
  "id": "theme.aurora",
  "name": "极光主题",
  "version": "1.0.0",
  "description": "冷调青绿与靛蓝自定义配色主题",
  "author": "AppDock",
  "apiVersion": 1,
  "themes": [
    {
      "id": "aurora",
      "name": "极光",
      "description": "冷调青绿与靛蓝",
      "dark": {
        "bg": "#0a0e1a",
        "topbar": "#0f1526",
        "sidebar": "#080c16",
        "drawerBg": "#101728",
        "drawerBgDeep": "#0a101d",
        "modalBg": "#121a2e",
        "modalBgDeep": "#0c1220",
        "toastBg": "#0e1628",
        "text": "#e8eefb",
        "text2": "#b4c0d8",
        "muted": "#74839f",
        "ink": "#060912",
        "accent": "#2dd4bf",
        "accent2": "#818cf8",
        "warn": "#fbbf24",
        "warnSoft": "#fde68a",
        "ok": "#34d399",
        "okSoft": "#a7f3d0",
        "danger": "#f87171",
        "dangerSoft": "#fecaca",
        "overlayRgb": "#ffffff",
        "overlayGain": 1.0,
        "scrim": "#020617",
        "scrimGain": 1.0
      },
      "light": {
        "bg": "#f4f7fb",
        "topbar": "#ffffff",
        "sidebar": "#e9eff7",
        "drawerBg": "#ffffff",
        "drawerBgDeep": "#eef3f9",
        "modalBg": "#ffffff",
        "modalBgDeep": "#f2f6fb",
        "toastBg": "#ffffff",
        "text": "#101828",
        "text2": "#475467",
        "muted": "#667085",
        "ink": "#0b1220",
        "accent": "#0d9488",
        "accent2": "#4f46e5",
        "warn": "#b45309",
        "warnSoft": "#92400e",
        "ok": "#047857",
        "okSoft": "#065f46",
        "danger": "#dc2626",
        "dangerSoft": "#b91c1c",
        "overlayRgb": "#101828",
        "overlayGain": 1.0,
        "scrim": "#0b1220",
        "scrimGain": 1.0
      }
    }
  ]
}
```

> 上例取自官方插件仓库 `EasyGame-Vac/appdock-plugins` 的 `plugins/theme-aurora/plugin.json`。

## 2. 约束

- `themes` 必须是数组，最多 16 套；每套必须提供**完整**的 `dark` 和 `light` 两套调色板。
- `id`：主题内唯一，合法 id（字母数字、`.`、`_`、`-`），≤64 字符。
- `name`：必填、非空，≤48 字符；`description` 可选，≤240 字符。
- 语言包字段 `locales` 为另一类纯数据插件，见 [locale.md](locale.md)。
- `dark` / `light` 每个都必须包含以下 24 个字段，不能少也不能多：

| 类别 | 字段 |
| --- | --- |
| 背景 / 表面 | `bg`, `topbar`, `sidebar`, `drawerBg`, `drawerBgDeep`, `modalBg`, `modalBgDeep`, `toastBg` |
| 文字 | `text`, `text2`, `muted`, `ink` |
| 强调 / 语义 | `accent`, `accent2`, `warn`, `warnSoft`, `ok`, `okSoft`, `danger`, `dangerSoft` |
| 遮罩 | `overlayRgb`, `overlayGain`, `scrim`, `scrimGain` |

- 颜色字段（除两个 gain）必须是 `#RRGGBB` 格式的十六进制颜色；`overlayGain` / `scrimGain` 必须是 `0..=2` 的数字。
- 纯主题包可以省略 `entry`、`widgets`、`pages`；没有 UI、主题、语言包且没有 MCP 工具的清单会被拒绝。
- 主题可以和 `widgets` 或 `pages` 写在同一个插件里，但不能同时声明 `widgets` 和 `pages`；此时 `entry` 仍必填（用于 UI 部分）。

## 3. 使用方式

1. 安装/加载主题插件并启用（与普通插件相同的发现和启停机制）；`theme.aurora` 已列入 `preinstall-plugins.json`，首次启动会自动预装，也可在插件管理中手动安装。
2. 打开 **设置 → 配色主题**，插件主题会与内置主题一起显示；选择后立即生效。
3. 选择结果保存在 `%APPDATA%\AppDock\settings.ini`：

```text
plugin_theme=<plugin_id>:<theme_id>
```

例如：

```text
plugin_theme=theme.aurora:aurora
```

- 选择 `plugin_theme` 后，原内置 `color_theme` 仍保留作为回退；取消插件主题可回到内置配色。
- 主题不可用时（插件被禁用、目录移除、清单无效、主题 id 不存在）自动回退到内置配色，并在设置页 / Toast 中给出明确原因，不会静默变成其他主题。
- 修改插件主题文件后可在插件管理页「重新加载」使新主题生效。
- 开发版设置文件位于 `%APPDATA%\AppDockDev\settings.ini`，发布版位于 `%APPDATA%\AppDock\settings.ini`。

## 4. 示例与校验

- `EasyGame-Vac/appdock-plugins` 仓库 `plugins/theme-aurora/plugin.json`：纯主题插件示例。
- 官方目录校验脚本 `appdock-plugins/scripts/validate.mjs` 会检查主题清单结构与字段约束。
- 插件市场/安装预览会显示插件提供的主题列表；纯主题包无需下载入口程序即可安装（仍需确认清单）。

## 5. 与组件 / 页面的区别

| 形态 | 是否需要进程 | 是否占 UI 区域 | 数据/作用 |
| --- | --- | --- | --- |
| 组件型（Widget） | 是 | 控制台桌面卡片 | 交互 + 插件数据 |
| 页面型（Page / 插件页） | 是 | 主内容区完整页面 | 交互 + 插件数据 |
| 主题型（Theme） | 纯主题包不需要 | 不占 UI 区域，应用到全局配色 | 仅 `plugin.json` 调色板数据 |

相关文档：[组件型插件](widget.md) · [页面型插件](page.md) · [插件文档索引](README.md)
