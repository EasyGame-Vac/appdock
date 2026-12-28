# 实机素材（console-tidy 场景）

- `tidy_scene_v12.mp4` —— 1920×1080 / 60fps / **20s** 的**真实 AppDock 渲染录像**，完整录制
  「乱桌面 → 小坞对话框输入 → 预览/确认 → 小坞整理动画」链路：
  - 来源：开发版 `--scene console-tidy`（调试专用场景，见 `apps/desktop/src/main.rs::scene_console_tidy`
    与 `crates/appdock-ui/src/components/console/mod.rs::maybe_init_console_tidy_scene`）
  - 录制方式：Rune 无头渲染 `--video`（不弹窗口、不注入键鼠、不操作你的屏幕窗口；不连模型）
  - 隔离环境：`env/`（APPDATA / LOCALAPPDATA 指向本目录，不读不写用户真实设置；`console.ini` 不落盘）
  - 时间线：0.3s 乱序桌面 → 1.23s 小坞浮窗打开 → 1.9s 输入「以「工作 / 娱乐分区」风格整理桌面」
    → 3.63s 发送 → 4.43s 回复 + 虚线落位预览 + 内联确认条 → 6.93s 点「应用排序」
    → 真实整理动画 → ~17.3s 全部归位（6 张卡排成一行）
  - 预览/确认/应用/整理动画走的都是生产代码（`ai_layout_preview` / `ai_preview_apply` /
    `ai_apply_console_order` / `start_layout_tidy_animation`）；只有「助手回复文字 + 模型名」
    是录制脚本用 UI 状态模拟的（本机 OpenCode Go 额度耗尽，免费模型调用 AppDock MCP 不稳定）

## 重录

```powershell
python preview/promo-tidy/v0.1/real/record_real.py
```

## 抽帧检查

```powershell
python preview/promo-tidy/v0.1/real/extract_sheet.py preview/promo-tidy/v0.1/real/tidy_scene_v12.mp4 sheet.jpg 0.3 1.5 2.5 3.3 4.8 6.0 7.2 9.0 11.0 13.0 15.0 17.0
```

## 成片里的用法

`preview/promo-tidy/v0.1/render_scenes.py::render_tidy` 直接全屏铺这份录像（`t_rec = t - tidy_begin + 0.1`），
只在顶部/底部加半透明品牌条，不遮挡 AppDock 界面。

## 遗留说明

- 录制脚本里的「小坞回复文字 / 模型名」是 UI 状态模拟；小坞面板底部仍显示
  「未找到 OpenCode CLI」状态行（隔离环境里没配 `APPDOCK_OPENCODE_BIN`）。
- 如需完全真实的端到端流程（OpenCode 模型真的调用 AppDock MCP），需要本机有可用模型配额并配置
  `APPDOCK_OPENCODE_BIN`。
