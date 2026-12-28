# AppDock 小坞整理桌面 · 真实实机录屏版（v0.1）

16 秒、1080p、带中文配音 / 字幕 / 合成配乐的产品宣传短片，核心整理段落全部使用真实 AppDock 桌面录屏，不再用模拟动画代替。

## 成片

- `appdock_real_promo_1080p.mp4` —— 1920×1080 / 30fps / 16.0s / H.264 + AAC，字幕已内嵌
- `subtitles.srt` —— 7 条字幕
- `timeline.json` —— 段落与字幕时间轴
- `cover_16x9.png` —— 封面（无字幕条）
- `real/appdock_real_recording.mp4` —— 原始真实录屏（用户提供，9.7s / 30fps）
- `build_real_promo.py` —— 一键构建脚本

## 结构（16s）

| 时间 | 段落 | 画面 |
| --- | --- | --- |
| 0–0.65s | 整理前 | 真实 AppDock 桌面（音乐 / 笔记 / 本地项目 / 标题卡片散放） |
| 0.65–8.8s | 真实整理 | 交叉淡入真实录屏中的小坞整理动画（2.56–9.65s，约 0.92× 速度）：小坞逐件搬运卡片，把桌面收束为顶部整齐一排；底部字幕条遮盖源录屏中的录制控制条与调试提示 |
| 8.8–16.0s | 片尾 | AppDock 品牌、GitHub 仓库卡片（EasyGame-Vac/appdock）与小坞挥手 |

## 旁白（复用 promo-tidy/v0.1 的 edge-tts 音频）

1. 如果桌面，也能有自己的秩序？
2. 让小坞接过整理，桌面自己回到秩序。
3. AppDock 开源免费，GitHub 搜索 EasyGame-Vac 斜杠 appdock，一起把桌面带向未来。

## 重建

在仓库根目录执行：

```powershell
python preview/promo-real/v0.1/build_real_promo.py        # 渲染成片 + 字幕/时间轴/音频
python preview/promo-real/v0.1/build_real_promo.py cover  # 生成封面
```

依赖：`python`、`Pillow`、`numpy`、`opencv-python`、`scipy`、`imageio-ffmpeg`。
