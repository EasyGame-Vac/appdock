"""从叙事版时间轴生成封面（16:9 / 16:10）与检查帧。"""
from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import cv2
from PIL import Image

import build
import render_scenes as rs
from build import OUT, W, H


def cover_16x9(t: float = 2.86) -> Image.Image:
    """精选时刻：开场「有序归位」完成、标题齐备；封面不叠字幕条。"""
    fr = rs.render_frame(t)
    im = Image.fromarray(cv2.cvtColor(fr, cv2.COLOR_BGR2RGB))
    # 抹掉底部字幕条：用同一时刻无字幕版本覆盖底部区域
    saved = rs.add_captions
    rs.add_captions = lambda frame, _t: None  # type: ignore[assignment]
    try:
        clean = Image.fromarray(cv2.cvtColor(rs.render_frame(t), cv2.COLOR_BGR2RGB))
    finally:
        rs.add_captions = saved  # type: ignore[assignment]
    im.paste(clean.crop((0, 910, W, H)), (0, 910))
    return im


def cover_bilibili() -> Image.Image:
    """B站推荐 1146×717（16:10）：同构图裁切并叠加标题文字。"""
    im = cover_16x9()
    # 选中文字最完整区域：整幅 16:9 等比缩放到高度 717 -> 宽 1275，再水平裁 1146
    w = int(round(717 * W / H))
    small = im.resize((w, 717), Image.Resampling.LANCZOS)
    x0 = (w - 1146) // 2
    return small.crop((x0, 0, x0 + 1146, 717))


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    c1 = cover_16x9()
    c1.save(OUT / "cover_16x9.png")
    c2 = cover_bilibili()
    c2.save(OUT / "cover_bilibili_1146x717.png")
    print("covers:", c1.size, c2.size)
