# AppDock 文档

AppDock 是面向 Windows 的原生桌面软件启动器与插件化工作台。文档按读者角色拆分：

## 从哪里开始

| 你是 | 推荐阅读 |
| --- | --- |
| 第一次了解 / 安装使用 | [项目 README](../README.md) → [用户指南](user-guide.md) |
| 想写插件 / 主题 / 语言包 | [插件开发总览](plugins/README.md)、[小组件](plugins/widget.md)、[插件页](plugins/page.md)、[主题](plugins/theme.md)、[语言包](plugins/locale.md) |
| 想参与客户端开发 / 发版 | [开发与发布指南](development.md) |
| 想了解早期架构和交互设计 | [plugins/README.md](plugins/README.md) 与下方「设计规范与历史文档」 |

## 文档目录

### 用户文档

- [user-guide.md](user-guide.md)：安装 / 更新、发布版与开发版、界面功能、控制台桌面、软件库、小组件、插件市场、AI 助手、设置、多语言、数据目录、排障与安全边界。

### 开发者文档

- [development.md](development.md)：环境与命令、通道 / 数据目录隔离、调试面板、无头场景、版本发布流程、CI 校验与代码结构。
- [plugins/README.md](plugins/README.md)：插件包清单、通信协议、声明式 UI 节点、消息 / 任务 / MCP 工具、限制与安装目录。
- [plugins/widget.md](plugins/widget.md)：组件型插件（控制台桌面小组件）。
- [plugins/page.md](plugins/page.md)：页面型插件（插件页 / Page）。
- [plugins/theme.md](plugins/theme.md)：主题型插件（纯数据调色板）。
- [plugins/locale.md](plugins/locale.md)：语言包插件（纯数据多语言）。

### 设计规范与历史文档

这些文档记录设计取舍与早期方案，部分细节可能晚于/早于当前实现；遇到与最新协议冲突时，以 [plugins/README.md](plugins/README.md) 和源码为准。

- [plugin-system.md](plugin-system.md)：插件系统 v1 早期的设计与实现记录。
- [console-interaction-motion-spec.md](console-interaction-motion-spec.md)：控制台交互与动效规范。
- [big-picture-spec.md](big-picture-spec.md)：全屏 / 大屏模式设计稿。
- [ai-integration-spec.md](ai-integration-spec.md)：AI 接入边界、MCP / ACP 分工与权限设计。
- [notification-design.md](notification-design.md)：Toast / 活动中心 / 页面提示的统一通知设计。

### 版本记录

- [CHANGELOG.md](../CHANGELOG.md)：按版本记录重要变更。

## 相关仓库

- [EasyGame-Vac/appdock-plugins](https://github.com/EasyGame-Vac/appdock-plugins)：官方目录与示例插件（种子插件、Git 项目、主题、语言包、本地项目等）。
