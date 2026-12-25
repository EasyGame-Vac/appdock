# 小坞整理桌面 · 宣传短片（v0.1，未来桌面叙事版）

这是一条 29 秒、1080p、带中文配音 / 字幕 / 合成氛围配乐的产品宣传短片。叙事不走「动画制作教程」，而是畅想未来的桌面系统：秩序、从容、每天更新的数字空间。

## 成片

- `appdock_tidy_promo_1080p.mp4` —— 1920×1080 / 30fps / 29.0s / H.264 + AAC，字幕已内嵌
- `subtitles.srt` —— 11 条字幕
- `timeline.json` —— 段落与字幕时间轴
- `cover_16x9.png` / `cover_bilibili_1146x717.png` —— 封面（无字幕条）
- `封面文案.md` —— 标题、简介、标签

## 结构（29s）

| 时间 | 段落 | 画面 |
| --- | --- | --- |
| 0–3.1s | 开场 · 愿景提问 | 散落图标沿轨道漂浮 → 被光带收束成整齐网格；「有序 / 从容 / 未来感」 |
| 3.1–7.7s | 宣言 | 「桌面不只是放下图标，而是每天都会更新的数字空间」；真实 AppDock 控制台画面 + 三张气质卡片 |
| 7.7–12.1s | 整理舞台 | **真实 AppDock 实机录像**（`real/tidy_scene_v6.mp4`，1920×1080/60fps/8s，来自 `--scene console-tidy` 无头录制）：6 张「系统功能」卡乱序开场，小坞 128×128 圆形小头像 + 气泡「我来整理啦 / 整理好啦」逐件抓起/搬运/放下 → 欢呼 → 离场；外层套「未来桌面」包装（渐变大字、气质标签、字幕） |
| 12.1–16.2s | 节奏 | 小坞浮窗齿轮 → 专属设置：整理动画开关 + 慢速 / 标准 / 快速 |
| 16.2–29.0s | 片尾 | 品牌、GitHub 仓库卡片 + Star 点击动效、小坞挥手、关键词条 |

## 旁白

1. 如果桌面，也能有自己的秩序？
2. 桌面不只是放下图标，而是每天都会更新的数字空间。
3. 让小坞接过整理，桌面自己回到秩序。
4. 早晚的节奏不同，整理的手感，想调就调。
5. AppDock 开源免费，GitHub 搜索 EasyGame-Vac 斜杠 appdock，一起把桌面带向未来。

## 重建

在仓库根目录执行：

```powershell
python preview/promo-tidy/v0.1/voice_and_audio.py   # edge-tts 配音 → 时间轴 → 混音 → 字幕
python preview/promo-tidy/v0.1/render_scenes.py all # 渲染整片（约 4–5 分钟）
python preview/promo-tidy/v0.1/extras.py            # 封面
```

需要 `python`、`Pillow`、`numpy`、`opencv-python`、`scipy`、`imageio-ffmpeg`、`edge-tts`（首次配音需要联网）。

## 素材来源

- 整理舞台：`real/tidy_scene_v6.mp4`（**真实 AppDock 实机录像**，见 `real/README.md`；由开发版 `--scene console-tidy` 无头录制，小坞头像帧 `assets/xiaowu-tidy-avatar-*.png` 由 AppDock 自身叠加）
- 片尾立绘：`assets/xiaowu-wave-*.png`（全身挥手，仅作品牌插画）
- 控制台截图：`assets/screenshots/home.png`
- 品牌图标：`assets/icon.png`
- 配音：edge-tts `zh-CN-XiaoyiNeural`（+18%）；配乐与音效：`build.py` 内全合成，无第三方版权素材

## 实机录像怎么来的

- `apps/desktop/src/main.rs::scene_console_tidy` + `crates/appdock-ui/src/components/console/mod.rs::maybe_init_console_tidy_scene`（仅 `#[cfg(debug_assertions)]`）+ `lib.rs::debug_play_layout_tidy`
- `python preview/promo-tidy/v0.1/real/record_real.py` 重录；使用 `real/env/` 隔离 APPDATA，不触碰用户配置，不写 `console.ini`
- 实机录像为 1920×1080、60fps、8.0s；整理动画 0.95s 起小坞出现，约 5.1s 结束

## 与源码的对应关系（真实性校准）

- 时长常量：`TIDY_APPEAR_DUR 0.24 / RUN 0.30 / GRAB 0.24 / CARRY 0.30 / PLACE 0.24 / CHEER 0.28 / LEAVE 0.24`（`crates/appdock-ui/src/lib.rs`）
- 速度：默认 `layout_tidy_speed = 0.85`（`time_scale`，整体缩放每帧与位移节奏）
- 组件姿态：`ITEM_PICK_BEATS`（抓起缩到 0.72 并上抬 8px、倾斜 -0.035；搬运上拱 24px；落位 1.04→0.97→1.0）
- 小坞：`TIDY_PET_W/H = 64×64` 的圆形头像，逐帧**硬切**（4 帧 / 6 帧）；出场在网格右下角；气泡 0.54s 淡入淡出
- 搬运次序：按目标的格子空位优先（与 `start_layout_tidy_animation` 的 `safe_order` 同逻辑）
