# 实机素材（console-tidy 场景）

- `tidy_scene_v6.mp4` —— 1920×1080 / 60fps / 8.0s 的**真实 AppDock 渲染录像**：
  - 来源：开发版 `--scene console-tidy`（调试专用场景，记录在 `scene_console_tidy.rs` 与 `apps/desktop/src/main.rs::scene_console_tidy`）
  - 录制方式：Rune 无头渲染 + `--video`（不弹窗口、不注入键鼠、不操作你屏幕上的窗口）
  - 隔离环境：`env/`（APPDATA / LOCALAPPDATA 指向本目录，不读不写用户真实设置；`console.ini` 不落盘）
  - 内容：6 张「系统功能」卡（2×2）以确定性乱序开场，`debug_play_layout_tidy()` 触发一次**真实 `layout_tidy` 动画**——128×128 小坞圆形头像帧、气泡、逐件抓起/搬运/放下、欢呼、离场，默认 0.85× 时约 5.1s 结束
  - 这一版**没有**调试撤销条（用 `debug_play_layout_tidy` 避开 `debug_test_layout_tidy` 里挂撤销条的那一步）

## 重录

```powershell
python preview/promo-tidy/v0.1/real/record_real.py
```

## 抽帧检查

```powershell
python preview/promo-tidy/v0.1/real/extract_sheet.py preview/promo-tidy/v0.1/real/tidy_scene_v6.mp4 sheet.jpg 0.2 1.2 2.2 3.2 4.2 5.2
```

## 成片里的用法

`preview/promo-tidy/v0.1/render_scenes.py::render_tidy` 直接读这份录像：裁出内容区（x 0..1300, y 58..436）放进 16:9 窗口卡片，外层保留「未来桌面」的渐变大字、气质标签与字幕。录像时间 `t_rec = t - tidy_begin + 0.1`。
