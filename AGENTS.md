# 项目约定

- 本项目（AppDock）仅在用户明确要求时才执行 `git commit` / `git push`；用户未明确要求时不要自动提交或推送。

## 发布版 / 开发版进程约束

- 本地开发、构建验证、重启操作只允许针对开发版工作区产物（默认 `D:\Self\appdock\target\debug\appdock-desktop.exe`）；优先使用 `.\scripts\dev-restart.ps1`。
- 禁止按进程名批量结束或重启 AppDock：`Stop-Process -Name appdock-desktop`、`taskkill /IM appdock-desktop.exe`、按窗口标题匹配等会同时杀掉已安装的发布版（`%LOCALAPPDATA%\Programs\AppDock\appdock-desktop.exe`）。
- 需要精确结束开发版时，用 `Win32_Process.ExecutablePath` 与开发版 exe 完整路径做大小写不敏感比较，只结束匹配 PID。
- 未经用户明确要求，不得结束、重启、覆盖安装发布版，也不得触发 stable 自更新；发布版只通过用户操作或明确发布新版本后更新。
- 修改代码后如需重启查看效果，只重启开发版；若发布版正在运行则保持其进程不动（两个通道可同时运行）。
