"""AppDock 小坞整理桌面 · 1080p 短片「未来桌面」叙事版渲染器。

与 build.py 共用：真实资产（小坞动作帧 + AppDock 图标）+ edge-tts 配音时间轴。
画面不展示动画制作过程与步骤讲解：只呈现「桌面有自己的秩序」的未来感场景。
"""
from __future__ import annotations

import math
import subprocess
import sys
from functools import lru_cache
from pathlib import Path

import cv2
import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

import build
from build import CYAN, FFMPEG, FPS, H, LAV, OUT, PINK, ROOT, SR, W, WHITE, ffmpeg

Raw = OUT / "render"
Raw.mkdir(parents=True, exist_ok=True)
ASSETS = ROOT / "assets"
SHOTS = ASSETS / "screenshots"
DATA = None
XFADE = 0.24

# ---------------------------------------------------------------- 字体
@lru_cache(maxsize=64)
def font_cn(size: int, weight: str = "Regular") -> ImageFont.FreeTypeFont:
    f = ImageFont.truetype(build.FONT_SC, size)
    try:
        f.set_variation_by_name(weight)
    except Exception:
        pass
    return f


@lru_cache(maxsize=32)
def font_en(size: int) -> ImageFont.FreeTypeFont:
    return ImageFont.truetype(build.FONT_EN, size)


@lru_cache(maxsize=32)
def font_lat(size: int) -> ImageFont.FreeTypeFont:
    return ImageFont.truetype(build.FONT_LAT, size)


@lru_cache(maxsize=32)
def font_mono(size: int) -> ImageFont.FreeTypeFont:
    return ImageFont.truetype(build.FONT_MONO, size)


# ---------------------------------------------------------------- 数学 / 缓动
def clamp(x, a=0.0, b=1.0):
    return max(a, min(b, x))


def smooth(x):
    x = clamp(x)
    return x * x * (3 - 2 * x)


def ease_out(x):
    x = clamp(x)
    return 1 - (1 - x) ** 3


def ease_in(x):
    x = clamp(x)
    return x**3


def ease_io(x):
    x = clamp(x)
    return 4 * x**3 if x < 0.5 else 1 - (-2 * x + 2) ** 3 / 2


def back_out(x, s=1.70158):
    x = clamp(x) - 1
    return 1 + (s + 1) * x**3 + s * x**2


def seg(t: float, t0: float, t1: float):
    if t < t0 or t >= t1:
        return False, 0.0
    return True, (t - t0) / max(1e-6, t1 - t0)


# ---------------------------------------------------------------- 源码节奏还原（crates/appdock-ui/src/components/console/tidy.rs / lib.rs）
# 时长常量与 lib.rs 的 TIDY_*_DUR 一致；默认速度 0.85×（prefs.layout_tidy_speed）。
TIDY_APPEAR_DUR = 0.24
TIDY_RUN_DUR = 0.30
TIDY_GRAB_DUR = 0.24
TIDY_CARRY_DUR = 0.30
TIDY_PLACE_DUR = 0.24
TIDY_CHEER_DUR = 0.28
TIDY_LEAVE_DUR = 0.24
TIDY_PET_W = 64.0
TIDY_PET_H = 64.0
TIDY_SPEED = 0.85  # 默认「标准」档


def _seq(beats: list[tuple[float, float | tuple[float, ...]]], local: float, easing: str = "ease_io") -> float:
    """按 Sequence<Beat> 的语义在 local 秒处插值（支持标量或元组向量）。"""
    if local <= beats[0][0]:
        return beats[0][1]
    for k in range(1, len(beats)):
        t0, v0 = beats[k - 1]
        t1, v1 = beats[k]
        if local <= t1:
            u = (local - t0) / max(1e-9, t1 - t0)
            if easing == "linear":
                pass
            elif easing == "ease_out":
                u = ease_out(u)
            elif easing == "ease_in":
                u = ease_in(u)
            else:
                u = ease_io(u)
            if isinstance(v0, tuple):
                return tuple(a + (b - a) * u for a, b in zip(v0, v1))
            return v0 + (v1 - v0) * u
    return beats[-1][1]


# tidy.rs: ITEM_PICK_BEATS —— 从 grab_start 起算（动画内秒，未乘 speed）
_ITEM_PICK_SCALE = [(0.0, 1.0), (0.10, 0.72), (TIDY_GRAB_DUR, 0.72), (TIDY_GRAB_DUR + TIDY_CARRY_DUR * 0.5, 0.76), (TIDY_GRAB_DUR + TIDY_CARRY_DUR, 0.80), (TIDY_GRAB_DUR + TIDY_CARRY_DUR + 0.08, 1.04), (TIDY_GRAB_DUR + TIDY_CARRY_DUR + 0.15, 0.97), (TIDY_GRAB_DUR + TIDY_CARRY_DUR + 0.22, 1.0)]
_ITEM_PICK_TY = [(0.0, 0.0), (0.10, -8.0), (TIDY_GRAB_DUR, -8.0), (TIDY_GRAB_DUR + TIDY_CARRY_DUR * 0.5, -24.0), (TIDY_GRAB_DUR + TIDY_CARRY_DUR, 0.0), (TIDY_GRAB_DUR + TIDY_CARRY_DUR + 0.08, 2.0), (TIDY_GRAB_DUR + TIDY_CARRY_DUR + 0.15, 0.0), (TIDY_GRAB_DUR + TIDY_CARRY_DUR + 0.22, 0.0)]
_ITEM_PICK_ROT = [(0.0, 0.0), (0.10, -0.035), (TIDY_GRAB_DUR, 0.0), (TIDY_GRAB_DUR + TIDY_CARRY_DUR * 0.5, 0.025), (TIDY_GRAB_DUR + TIDY_CARRY_DUR, 0.0), (TIDY_GRAB_DUR + TIDY_CARRY_DUR + 0.22, 0.0)]
_RUN_BOB_TY = [(0.0, 0.0), (TIDY_RUN_DUR * 0.5, -6.0), (TIDY_RUN_DUR, 0.0)]
_CARRY_ARC_TY = [(0.0, 0.0), (TIDY_CARRY_DUR * 0.5, -16.0), (TIDY_CARRY_DUR, 0.0)]


def frame_at(action: str, frame0: float, dur: float, clock: float) -> int:
    """frame_beats：dur 内均分为 N 帧硬切，返回当前帧号（clock 为动画内秒，未乘 speed）。"""
    n = 6 if action in ("run", "carry") else 4
    local = clock - frame0
    if local < 0 or local >= dur:
        return -1
    return min(n - 1, int(local / (dur / n)))


def bubble_state(clock: float, t_bubble: float, frame_dur: float = 0.54) -> tuple[float, float]:
    """BUBBLE_BEATS：opacity 0→1(0.06s,1.03)→1(0.12s,1.0)→1(0.42s)→0(0.54s,0.96)。"""
    local = clock - t_bubble
    if local < 0 or local >= frame_dur:
        return 0.0, 1.0
    opacity = _seq([(0.0, 0.0), (0.06, 1.0), (0.12, 1.0), (0.42, 1.0), (0.54, 0.0)], local, "linear")
    scale = _seq([(0.0, 0.92), (0.06, 1.03), (0.12, 1.0), (0.42, 1.0), (0.54, 0.96)], local, "ease_out")
    return opacity, scale


# ---------------------------------------------------------------- 预渲染素材
@lru_cache(maxsize=1)
def background() -> Image.Image:
    """1080p 深蓝极光渐变底（静态）。"""
    yy, xx = np.mgrid[0:H, 0:W].astype(np.float32)
    x = xx / W
    y = yy / H
    col = np.zeros((H, W, 3), np.float32)
    top = np.array([10, 18, 44], np.float32)
    mid = np.array([13, 25, 58], np.float32)
    bot = np.array([7, 12, 30], np.float32)
    col[:] = top
    col += (mid - top) * np.clip(1 - np.abs(y - 0.48) / 0.48, 0, 1)[..., None] ** 0.8
    col += (bot - mid) * np.clip((y - 0.5) / 0.5, 0, 1)[..., None]
    blobs = [
        (0.14, 0.62, 0.30, 0.42, (52, 36, 138), 0.55),
        (0.88, 0.28, 0.26, 0.42, (15, 92, 142), 0.45),
        (0.55, 0.95, 0.40, 0.30, (74, 34, 122), 0.28),
        (0.75, 0.75, 0.20, 0.28, (8, 119, 134), 0.25),
    ]
    for cx, cy, sx, sy, color, strength in blobs:
        d2 = ((x - cx) / sx) ** 2 + ((y - cy) / sy) ** 2
        col += np.exp(-d2 * 1.7)[..., None] * np.array(color, np.float32) * strength
    rng = np.random.default_rng(7)
    col += rng.normal(0, 1.0, (H, W, 1)).astype(np.float32)
    return Image.fromarray(np.clip(col, 0, 255).astype(np.uint8), "RGB")


def frame_base(t: float, tint: tuple[int, int, int] = (140, 110, 255)) -> Image.Image:
    """带轻微呼吸光与流动尘埃的背景帧。"""
    img = background().copy().convert("RGBA")
    glow = np.zeros((H // 4, W // 4, 4), np.uint8)
    yy, xx = np.mgrid[0 : H // 4, 0 : W // 4].astype(np.float32)
    cx = (0.22 + 0.03 * math.sin(t * 0.55)) * (W // 4)
    cy = (0.62 + 0.04 * math.cos(t * 0.43)) * (H // 4)
    g = np.exp(-(((xx - cx) / (W * 0.09)) ** 2 + ((yy - cy) / (H * 0.18)) ** 2) * 1.4)
    glow[..., 0], glow[..., 1], glow[..., 2] = tint[0], tint[1], tint[2]
    glow[..., 3] = np.clip(g * (40 + 14 * math.sin(t * 0.9)), 0, 255)
    up = cv2.resize(glow, (W, H), interpolation=cv2.INTER_LINEAR)
    base = Image.alpha_composite(img, Image.fromarray(up, "RGBA"))
    ov = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    d = ImageDraw.Draw(ov)
    rng = np.random.default_rng(20261225)
    for i in range(46):
        bx = rng.uniform(0, W)
        by = rng.uniform(0, H)
        r = rng.uniform(0.8, 2.6)
        speed = rng.uniform(4, 16)
        phase = rng.uniform(0, math.tau)
        px = (bx + math.sin(t * 0.35 + phase) * 26) % W
        py = (by - t * speed) % H
        tw = 0.5 + 0.5 * math.sin(t * rng.uniform(0.6, 1.8) + phase)
        alpha = int((35 + 95 * tw) * rng.uniform(0.35, 1.0))
        col = (255, 255, 255, alpha) if i % 3 else (150, 232, 255, alpha)
        d.ellipse([px - r, py - r, px + r, py + r], fill=col)
    return Image.alpha_composite(base, ov)


@lru_cache(maxsize=1)
def orbit_rings() -> list[Image.Image]:
    """未来感同心轨道环（预渲染、随 t 旋转）。"""
    rings = []
    for k, (r, width, col) in enumerate([(770, 2, (140, 220, 255, 64)), (600, 2, (170, 195, 255, 52)), (430, 3, (112, 224, 252, 40))]):
        S = 1700
        im = Image.new("RGBA", (S, S), (0, 0, 0, 0))
        d = ImageDraw.Draw(im)
        c = S / 2
        d.ellipse([c - r, c - r, c + r, c + r], outline=col, width=width)
        # 刻度点
        for a in range(0, 360, 45 if k == 0 else 30):
            rad = math.radians(a)
            px, py = c + math.cos(rad) * r, c + math.sin(rad) * r
            d.ellipse([px - 3, py - 3, px + 3, py + 3], fill=col[:3] + (min(255, col[3] * 3),))
        rings.append(im)
    return rings


def draw_rings(canvas: Image.Image, t: float, cx: float, cy: float, alpha: float = 1.0):
    if alpha <= 0.01:
        return
    for k, ring in enumerate(orbit_rings()):
        rot = t * (4.2 if k == 0 else -3.1 if k == 1 else 2.4) + k * 40
        r = ring.rotate(rot, resample=Image.Resampling.BICUBIC)
        if alpha < 0.995:
            rr, gg, bb, aa = r.split()
            aa = aa.point([int(v * alpha) for v in range(256)])
            r = Image.merge("RGBA", (rr, gg, bb, aa))
        canvas.alpha_composite(r, (int(cx - r.width / 2), int(cy - r.height / 2)))


def rounded_image(src: Image.Image, w: int, h: int, r: int, border: tuple[int, int, int, int] | None = None, border_w: int = 2) -> Image.Image:
    src = src.convert("RGBA").resize((w, h), Image.Resampling.LANCZOS)
    out = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    out.paste(src, (0, 0), rounded_mask(w, h, r))
    if border:
        b = Image.new("RGBA", (w, h), (0, 0, 0, 0))
        ImageDraw.Draw(b).rounded_rectangle([0, 0, w - 1, h - 1], r, outline=border, width=border_w)
        out = Image.alpha_composite(out, b)
    return out


def rounded_mask(w: int, h: int, r: int) -> Image.Image:
    m = Image.new("L", (w, h), 0)
    ImageDraw.Draw(m).rounded_rectangle([0, 0, w - 1, h - 1], r, fill=255)
    return m


def glass_panel(w: int, h: int, r: int = 28, fill=(17, 28, 58, 178), border=(150, 178, 255, 84), blur_pad: int = 26) -> Image.Image:
    pad = blur_pad + 14
    cw, ch = w + pad * 2, h + pad * 2
    shadow = Image.new("RGBA", (cw, ch), (0, 0, 0, 0))
    ImageDraw.Draw(shadow).rounded_rectangle([pad, pad + 10, pad + w - 1, pad + h + 9], r, fill=(0, 0, 0, 95))
    shadow = shadow.filter(ImageFilter.GaussianBlur(blur_pad))
    body = Image.new("RGBA", (cw, ch), (0, 0, 0, 0))
    d = ImageDraw.Draw(body)
    d.rounded_rectangle([pad, pad, pad + w - 1, pad + h - 1], r, fill=fill, outline=border, width=2)
    hi = np.zeros((2, w - 40, 4), np.uint8)
    hi[..., :3] = 255
    hi[..., 3] = (np.sin(np.linspace(0, 1, w - 40) * np.pi) ** 0.8 * 70).astype(np.uint8)
    body.paste(Image.fromarray(hi, "RGBA"), (pad + 20, pad + 2))
    return Image.alpha_composite(shadow, body)


def paste_center(canvas: Image.Image, im: Image.Image, cx: float, cy: float, alpha: float = 1.0, scale: float = 1.0, rotate: float = 0.0, clip: bool = False):
    if alpha <= 0.004 or not im:
        return
    if abs(scale - 1.0) > 1e-4:
        nw, nh = max(1, int(im.width * scale)), max(1, int(im.height * scale))
        im = im.resize((nw, nh), Image.Resampling.LANCZOS)
    if abs(rotate) > 0.05:
        im = im.rotate(rotate, resample=Image.Resampling.BICUBIC, expand=True)
    if alpha < 0.996:
        r, g, b, a = im.split()
        a = a.point([int(v * alpha) for v in range(256)])
        im = Image.merge("RGBA", (r, g, b, a))
    x = int(round(cx - im.width / 2))
    y = int(round(cy - im.height / 2))
    if clip:
        x0, y0 = max(0, x), max(0, y)
        x1, y1 = min(canvas.width, x + im.width), min(canvas.height, y + im.height)
        if x1 <= x0 or y1 <= y0:
            return
        im = im.crop((x0 - x, y0 - y, x1 - x, y1 - y))
        x, y = x0, y0
    canvas.alpha_composite(im, (x, y))


def gradient_text(canvas: Image.Image, xy: tuple[float, float], text: str, fnt, c1, c2, anchor: str = "la", alpha: float = 1.0, shadow: bool = True):
    if alpha <= 0.004:
        return 0, 0
    tmp = Image.new("L", (W, H), 0)
    ImageDraw.Draw(tmp).text(xy, text, font=fnt, fill=255, anchor=anchor)
    bb = tmp.getbbox()
    if not bb:
        return 0, 0
    if shadow:
        sh = tmp.filter(ImageFilter.GaussianBlur(14))
        sa = (np.asarray(sh, dtype=np.float32) * 0.55 * alpha).astype(np.uint8)
        layer = Image.new("RGBA", (W, H), (3, 8, 28, 0))
        layer.putalpha(Image.fromarray(sa, "L"))
        layer = Image.composite(Image.new("RGBA", (W, H), (3, 8, 28, 255)), Image.new("RGBA", (W, H), (3, 8, 28, 0)), Image.fromarray(sa, "L"))
        canvas.alpha_composite(layer, (0, 8))
    x0, y0, x1, y1 = bb
    t = (np.arange(y1 - y0, dtype=np.float32) / max(1, y1 - y0 - 1))[:, None]
    col = (np.array(c1, np.float32)[None, :] * (1 - t) + np.array(c2, np.float32)[None, :] * t).astype(np.uint8)
    col = np.broadcast_to(col[:, None, :], (y1 - y0, x1 - x0, 3)).copy()
    alpha_mask = (np.asarray(tmp.crop(bb), dtype=np.float32) * alpha).astype(np.uint8)
    rgba = np.dstack([col, alpha_mask])
    canvas.alpha_composite(Image.fromarray(rgba, "RGBA"), (x0, y0))
    return x1 - x0, y1 - y0


def pill(canvas: Image.Image, x: float, y: float, text: str, *, fnt=None, color=(238, 247, 255), bg=(16, 34, 70, 165), border=(130, 184, 255, 105), pad_x=28, h=56, dot=None, alpha=1.0, anchor="l"):
    if alpha <= 0.004:
        return 0
    fnt = fnt or font_cn(29, "Medium")
    bb = ImageDraw.Draw(canvas).textbbox((0, 0), text, font=fnt)
    tw = bb[2] - bb[0]
    dot_w = 26 if dot else 0
    w = pad_x * 2 + tw + dot_w
    ox = x if anchor == "l" else (x - w / 2 if anchor == "m" else x - w)
    r = h / 2
    ov = Image.new("RGBA", (int(w) + 4, int(h) + 4), (0, 0, 0, 0))
    d = ImageDraw.Draw(ov)
    d.rounded_rectangle([1, 1, w + 1, h + 1], r, fill=bg[:3] + (int(bg[3] * alpha),), outline=border[:3] + (int(border[3] * alpha),), width=2)
    if dot:
        d.ellipse([pad_x - 2, h / 2 - 6 + 1, pad_x + 10, h / 2 + 6 + 1], fill=dot[:3] + (int(255 * alpha),))
    d.text((pad_x + dot_w - bb[0] / 2 + 1, h / 2 + 1), text, font=fnt, fill=color + (int(255 * alpha),), anchor="lm")
    canvas.alpha_composite(ov, (int(ox) - 1, int(y) - 1))
    return w


@lru_cache(maxsize=160)
def sprite(action: str, frame: int, scale: float = 1.0) -> Image.Image:
    path = ASSETS / f"xiaowu-tidy-{action}-{frame}.png"
    im = Image.open(path).convert("RGBA")
    if abs(scale - 1.0) > 1e-4:
        im = im.resize((int(im.width * scale), int(im.height * scale)), Image.Resampling.LANCZOS)
    return im


@lru_cache(maxsize=8)
def wave_sprite(i: int, scale: float = 1.0) -> Image.Image:
    im = Image.open(ASSETS / f"xiaowu-wave-{i % 4}.png").convert("RGBA")
    return im.resize((int(im.width * scale), int(im.height * scale)), Image.Resampling.LANCZOS)


@lru_cache(maxsize=12)
def avatar_frame(action: str = "appear", frame: int = 0, size: int = 128) -> Image.Image:
    im = Image.open(ASSETS / f"xiaowu-tidy-avatar-{action}-{frame}.png").convert("RGBA")
    im = im.resize((size, size), Image.Resampling.LANCZOS)
    mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(mask).ellipse([1, 1, size - 2, size - 2], fill=255)
    out = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    out.paste(im, (0, 0), mask)
    ring = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    ImageDraw.Draw(ring).ellipse([1, 1, size - 2, size - 2], outline=(120, 232, 255, 220), width=4)
    return Image.alpha_composite(out, ring)


@lru_cache(maxsize=8)
def app_icon(size: int = 96) -> Image.Image:
    im = Image.open(ASSETS / "icon.png").convert("RGBA").resize((size, size), Image.Resampling.LANCZOS)
    mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(mask).rounded_rectangle([0, 0, size - 1, size - 1], int(size * 0.23), fill=255)
    out = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    out.paste(im, (0, 0), mask)
    return out


@lru_cache(maxsize=16)
def make_tile(kind: int, size: int = 128) -> Image.Image:
    """合成桌面风格 App 图标（深色玻璃底 + 矢量符号），风格对齐 AppDock 控制台图标。"""
    S = 4
    n = size * S
    palettes = [
        ((30, 44, 94), (52, 108, 232), (150, 232, 255)),
        ((62, 34, 102), (183, 128, 255), (255, 196, 244)),
        ((15, 66, 86), (42, 196, 213), (190, 255, 245)),
        ((98, 44, 78), (255, 134, 186), (255, 222, 211)),
        ((40, 62, 96), (116, 164, 255), (212, 240, 255)),
        ((22, 42, 76), (72, 196, 238), (167, 243, 255)),
    ]
    base, accent, hi = palettes[kind % len(palettes)]
    im = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    ImageDraw.Draw(im).rounded_rectangle([0, 0, n - 1, n - 1], int(n * 0.24), fill=base)
    yy = np.linspace(0, 1, n)[:, None]
    xx = np.linspace(0, 1, n)[None, :]
    ga = np.clip(1 - (yy * 0.85 + xx * 0.25), 0, 1) ** 1.4
    grad = np.zeros((n, n, 4), np.float32)
    for k in range(3):
        grad[..., k] = base[k] + (accent[k] - base[k]) * (0.25 + 0.55 * np.clip(1 - yy, 0, 1)) + ga * 38
    grad = np.clip(grad, 0, 255).astype(np.uint8)
    grad[..., 3] = 255
    mask = rounded_mask(n, n, int(n * 0.24))
    im = Image.alpha_composite(im, Image.composite(Image.fromarray(grad, "RGBA"), Image.new("RGBA", (n, n), (0, 0, 0, 0)), mask))
    d = ImageDraw.Draw(im)
    c = n / 2
    u = n / 100
    lw = int(n * 0.055)
    if kind == 0:  # 音乐
        d.ellipse([c - 20 * u, c + 12 * u, c - 2 * u, c + 30 * u], fill=hi)
        d.ellipse([c + 10 * u, c + 4 * u, c + 28 * u, c + 22 * u], fill=hi)
        d.line([(c - 4 * u, c + 20 * u), (c - 4 * u, c - 24 * u), (c + 26 * u, c - 32 * u), (c + 26 * u, c + 12 * u)], fill=hi, width=lw, joint="curve")
    elif kind == 1:  # 笔记
        d.rounded_rectangle([c - 26 * u, c - 28 * u, c + 26 * u, c + 28 * u], 8 * u, outline=hi, width=lw)
        for k in range(3):
            d.line([(c - 14 * u, c - 12 * u + k * 13 * u), (c + 14 * u, c - 12 * u + k * 13 * u)], fill=hi, width=int(lw * 0.8))
    elif kind == 2:  # 终端
        d.line([(c - 24 * u, c - 14 * u), (c - 8 * u, c), (c - 24 * u, c + 14 * u)], fill=hi, width=lw, joint="curve")
        d.line([(c + 2 * u, c + 16 * u), (c + 24 * u, c + 16 * u)], fill=hi, width=lw)
    elif kind == 3:  # 照片
        d.rounded_rectangle([c - 28 * u, c - 22 * u, c + 28 * u, c + 22 * u], 7 * u, outline=hi, width=lw)
        d.ellipse([c - 16 * u, c - 12 * u, c - 6 * u, c - 2 * u], fill=hi)
        d.polygon([(c - 22 * u, c + 18 * u), (c - 4 * u, c - 2 * u), (c + 10 * u, c + 12 * u), (c + 16 * u, c + 6 * u), (c + 24 * u, c + 18 * u)], fill=hi)
    elif kind == 4:  # 浏览器
        d.ellipse([c - 27 * u, c - 27 * u, c + 27 * u, c + 27 * u], outline=hi, width=lw)
        d.line([(c - 27 * u, c), (c + 27 * u, c)], fill=hi, width=int(lw * 0.75))
        d.ellipse([c - 13 * u, c - 27 * u, c + 13 * u, c + 27 * u], outline=hi, width=int(lw * 0.75))
    else:  # 文件夹
        d.polygon([(c - 28 * u, c - 20 * u), (c - 8 * u, c - 20 * u), (c - 2 * u, c - 12 * u), (c + 28 * u, c - 12 * u), (c + 28 * u, c + 22 * u), (c - 28 * u, c + 22 * u)], fill=hi)
        d.rounded_rectangle([c - 28 * u, c - 6 * u, c + 28 * u, c + 24 * u], 6 * u, fill=accent)
    d.rounded_rectangle([1, 1, n - 2, n - 2], int(n * 0.24), outline=(255, 255, 255, 70), width=max(2, int(n * 0.014)))
    im = im.resize((size, size), Image.Resampling.LANCZOS)
    pad = 22
    out = Image.new("RGBA", (size + pad * 2, size + pad * 2), (0, 0, 0, 0))
    sh = Image.new("RGBA", out.size, (0, 0, 0, 0))
    ImageDraw.Draw(sh).rounded_rectangle([pad + 3, pad + 10, pad + size - 3, pad + size + 8], int(size * 0.24), fill=(0, 0, 0, 115))
    sh = sh.filter(ImageFilter.GaussianBlur(11))
    out = Image.alpha_composite(out, sh)
    out.alpha_composite(im, (pad, pad))
    return out


# ---------------------------------------------------------------- 整理动画（严格按 tidy.rs / lib.rs 源码还原）
# 真实资产：xiaowu-tidy-avatar-*.png（128×128 圆形头像帧，代码里作为 64×64 的 TidyPet 播放）
# 舞台网格：5 列 × 2 行（顶栏 60px 不参与），与小坞的 appear_anchor/index 计算一致。
TIDY_START = 0.0
STAGE_RECT = (110, 252, 1210, 540)
GRID_COLS, GRID_ROWS = 5, 2
TILE_W, TILE_H = 156.0, 196.0
GRID_GAP_X, GRID_GAP_Y = 28.0, 34.0
STAGE_GRID_ORIGIN = (STAGE_RECT[0] + 56.0, STAGE_RECT[1] + 70.0)
MESSY = {0: (0, 0), 1: (3, 1), 2: (1, 0), 3: (4, 0), 4: (2, 1), 5: (0, 1)}
TIDY = {0: (0, 0), 1: (1, 0), 2: (2, 0), 3: (3, 0), 4: (4, 0), 5: (0, 1)}
MOVE_ORDER = [1, 2, 3, 4]


@lru_cache(maxsize=24)
def tidy_avatar(action: str, frame: int, scale: float = 1.0) -> Image.Image:
    """真实整理头像帧（xiaowu-tidy-avatar-*.png，128×128 圆形透明头像）。"""
    im = Image.open(ASSETS / f"xiaowu-tidy-avatar-{action}-{frame}.png").convert("RGBA")
    if abs(scale - 1.0) > 1e-4:
        im = im.resize((max(1, int(im.width * scale)), max(1, int(im.height * scale))), Image.Resampling.LANCZOS)
    return im


def grid_pos(rect, col: float, row: float) -> tuple[float, float]:
    """桌面网格项中心（屏幕坐标）——与 AppDock 网格槽位同构。"""
    ox, oy = STAGE_GRID_ORIGIN
    return (ox + col * (TILE_W + GRID_GAP_X) + TILE_W / 2, oy + row * (TILE_H + GRID_GAP_Y) + TILE_H / 2)


def item_rect_local(col: int, row: int) -> tuple[float, float, float, float]:
    """相当于 DeskLayout::item_rect（网格局部坐标）。"""
    return (
        col * (TILE_W + GRID_GAP_X),
        row * (TILE_H + GRID_GAP_Y),
        TILE_W,
        TILE_H,
    )


def anchor_local(col: int, row: int) -> tuple[float, float]:
    """start_layout_tidy_animation 的 anchor()：小坞悬浮在组件右上角。"""
    lx, ly, rw, _rh = item_rect_local(col, row)
    return (lx + rw - 20.0, ly + 22.0)


def local_to_screen(lx: float, ly: float) -> tuple[float, float]:
    return (STAGE_GRID_ORIGIN[0] + lx, STAGE_GRID_ORIGIN[1] + ly)


def tidy_schedule(t_start: float):
    """按源码 lib.rs 的顺序搬运调度，返回各阶段与总时长（屏幕时钟秒，已乘 speed）。"""
    speed = TIDY_SPEED
    grid_w = GRID_COLS * TILE_W + (GRID_COLS - 1) * GRID_GAP_X
    grid_h = max(r for r in range(2)) * (TILE_H + GRID_GAP_Y) + TILE_H
    appear_local = (grid_w - TIDY_PET_W * 0.5 - 18.0, grid_h - TIDY_PET_H * 0.5 - 18.0)
    moves = []
    prev = None
    t_anim = TIDY_APPEAR_DUR
    for i in MOVE_ORDER:
        run_start = t_anim
        grab_start = run_start + TIDY_RUN_DUR
        carry_start = grab_start + TIDY_GRAB_DUR
        place_start = carry_start + TIDY_CARRY_DUR
        place_end = place_start + TIDY_PLACE_DUR
        run_from = prev if prev else appear_local
        old_local = anchor_local(*MESSY[i])
        new_local = anchor_local(*TIDY[i])
        moves.append({
            "i": i,
            "run_from": run_from,
            "old": old_local,
            "new": new_local,
            "old_center": grid_pos(STAGE_RECT, *MESSY[i]),
            "new_center": grid_pos(STAGE_RECT, *TIDY[i]),
            "run_start": run_start,
            "grab_start": grab_start,
            "carry_start": carry_start,
            "place_start": place_start,
            "place_end": place_end,
        })
        prev = new_local
        t_anim = place_end
    cheer_start = t_anim
    leave_start = cheer_start + TIDY_CHEER_DUR
    leave_end = leave_start + TIDY_LEAVE_DUR
    return {
        "speed": speed,
        "appear": appear_local,
        "moves": moves,
        "last": prev,
        "cheer_start": cheer_start,
        "leave_start": leave_start,
        "leave_end": leave_end,
        "total": leave_end / speed,
    }


def tidy_state(t: float, t_start: float):
    """真实整理动画在时刻 t 的状态：组件位置/缩放/倾斜、小坞动作帧（硬切）、气泡。"""
    sched = tidy_schedule(t_start)
    speed = sched["speed"]
    clock = (t - t_start) * speed  # 动画内秒（time_scale 后）
    state = {
        "items": [],
        "pet": None,
        "pet_pos": None,
        "bubble": None,
        "done": False,
        "clock": clock,
    }
    # 组件：默认旧位；被抓起后套 ITEM_PICK_BEATS，搬运期叠加外层位移
    for i in range(6):
        state["items"].append({"center": grid_pos(STAGE_RECT, *MESSY[i]), "scale": 1.0, "ty": 0.0, "rot": 0.0, "alpha": 1.0})
    if clock < 0:
        return state
    if clock >= sched["leave_end"]:
        state["done"] = True
        # 全部归位；气泡在欢呼时刻弹出 0.54s
        for m in sched["moves"]:
            it = state["items"][m["i"]]
            it["center"] = grid_pos(STAGE_RECT, *TIDY[m["i"]])
        state["bubble"] = ("整理好啦", sched["cheer_start"])
        return state

    for m in sched["moves"]:
        i = m["i"]
        it = state["items"][i]
        # 选中项：外层位移（carry_start 起，TIDY_CARRY_DUR 内 EASE_IN_OUT）+ 内层 ITEM_PICK_BEATS
        local = clock - m["grab_start"]
        if clock >= m["grab_start"]:
            pick_local = local
            sc = _seq(_ITEM_PICK_SCALE, pick_local, "ease_out")
            ty = _seq(_ITEM_PICK_TY, pick_local, "ease_out")
            rot = _seq(_ITEM_PICK_ROT, pick_local, "ease_out")
            it["scale"] = sc
            it["ty"] = ty
            it["rot"] = rot
        # 外层水平位移：从 carry_start 开始，到 carry_start+TIDY_CARRY_DUR 结束（EASE_IN_OUT）
        if clock >= m["carry_start"]:
            u = clamp((clock - m["carry_start"]) / TIDY_CARRY_DUR)
            e = ease_io(u)
            x_ = m["old_center"][0] + (m["new_center"][0] - m["old_center"][0]) * e
            y_ = m["old_center"][1] + (m["new_center"][1] - m["old_center"][1]) * e
            it["center"] = (x_, y_)
            if u >= 1.0:
                it["center"] = m["new_center"]
        if clock >= m["place_end"]:
            # 已落位：回到正常姿态（ITEM_PICK_BEATS 在 place 结束 +0.22 处收尾，这里放回静止）
            it["center"] = m["new_center"]
            it["scale"] = 1.0
            it["ty"] = 0.0
            it["rot"] = 0.0

    # 小坞动作轨
    # 1) appear：右下角现身
    if clock < TIDY_APPEAR_DUR:
        fi = frame_at("appear", 0.0, TIDY_APPEAR_DUR, clock)
        if fi >= 0:
            state["pet"] = ("appear", fi)
            state["pet_pos"] = local_to_screen(*sched["appear"])
        state["bubble"] = ("我来整理啦", 0.0)
        return state

    cur_move = None
    for m in sched["moves"]:
        if m["run_start"] <= clock < m["place_end"]:
            cur_move = m
            break
    if cur_move is not None:
        m = cur_move
        if clock < m["grab_start"]:
            # 小跑：外层位移 old - run_from，TIDY_RUN_DUR 内 EASE_IN_OUT；内层 RUN_BOB_BEATS + 6 帧硬切
            u = clamp((clock - m["run_start"]) / TIDY_RUN_DUR)
            e = ease_io(u)
            lx = m["run_from"][0] + (m["old"][0] - m["run_from"][0]) * e
            ly = m["run_from"][1] + (m["old"][1] - m["run_from"][1]) * e
            bob = _seq(_RUN_BOB_TY, (clock - m["run_start"]) % TIDY_RUN_DUR, "ease_io")
            fi = frame_at("run", m["run_start"], TIDY_RUN_DUR, clock)
            state["pet"] = ("run", max(0, fi))
            state["pet_pos"] = local_to_screen(lx, ly + bob)
        else:
            # grab / carry / place：外层位移 old→new 在 carry 窗口内，内层 CARRY_ARC_BEATS 上拱
            u = clamp((clock - m["carry_start"]) / TIDY_CARRY_DUR) if clock >= m["carry_start"] else 0.0
            e = ease_io(u) if clock >= m["carry_start"] else 0.0
            lx = m["old"][0] + (m["new"][0] - m["old"][0]) * e
            ly = m["old"][1] + (m["new"][1] - m["old"][1]) * e
            arc = _seq(_CARRY_ARC_TY, clock - m["carry_start"], "ease_io") if clock >= m["carry_start"] else 0.0
            state["pet_pos"] = local_to_screen(lx, ly + arc)
            fi = frame_at("grab", m["grab_start"], TIDY_GRAB_DUR, clock)
            if fi >= 0:
                state["pet"] = ("grab", fi)
            else:
                fi = frame_at("carry", m["carry_start"], TIDY_CARRY_DUR, clock)
                if fi >= 0:
                    state["pet"] = ("carry", fi)
                else:
                    fi = frame_at("place", m["place_start"], TIDY_PLACE_DUR, clock)
                    if fi >= 0:
                        state["pet"] = ("place", fi)
        return state

    # 2) cheer + leave：在最后落位处（last_anchor）
    if clock < sched["leave_start"]:
        fi = frame_at("cheer", sched["cheer_start"], TIDY_CHEER_DUR, clock)
        state["pet"] = ("cheer", max(0, fi))
        state["pet_pos"] = local_to_screen(*sched["last"])
    elif clock < sched["leave_end"]:
        fi = frame_at("leave", sched["leave_start"], TIDY_LEAVE_DUR, clock)
        state["pet"] = ("leave", max(0, fi))
        state["pet_pos"] = local_to_screen(*sched["last"])
    if clock >= sched["cheer_start"]:
        state["bubble"] = ("整理好啦", sched["cheer_start"])
    return state


def draw_dashed_placeholder(canvas: Image.Image, cx: float, cy: float, alpha: float, color=(130, 190, 255), w=134, h=134):
    if alpha <= 0.01:
        return
    ov = Image.new("RGBA", (w + 8, h + 8), (0, 0, 0, 0))
    d = ImageDraw.Draw(ov)
    col = color + (int(100 * alpha),)
    x0, y0, x1, y1 = 4, 4, w + 3, h + 3
    L = 22
    for ax, ay, sx, sy in ((x0, y0, 1, 1), (x1, y0, -1, 1), (x0, y1, 1, -1), (x1, y1, -1, -1)):
        d.line([(ax + sx * L, ay), (ax, ay), (ax, ay + sy * L)], fill=col, width=3, joint="curve")
    canvas.alpha_composite(ov, (int(cx - (w + 8) / 2), int(cy - (h + 8) / 2)))


def draw_stage(canvas: Image.Image, t: float, alpha: float, t_start: float, show_pet: bool = True):
    """整理舞台：AppDock 控制台网格 + 6 个桌面项 + 小坞头像逐件搬运（严格按源码节奏）。"""
    if alpha <= 0.005:
        return
    x, y, w, h = STAGE_RECT
    panel = glass_panel(w, h, 30, fill=(11, 21, 49, 162), border=(145, 176, 255, 96))
    paste_center(canvas, panel, x + w / 2, y + h / 2, alpha=alpha)
    layer = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    d = ImageDraw.Draw(layer)
    # 控制台顶栏（与真实界面一致：顶栏 → 网格区）
    d.rounded_rectangle([x + 26, y + 18, x + 54, y + 46], 7, fill=(72, 154, 255, 230), outline=(160, 220, 255, 220), width=2)
    d.text((x + 66, y + 31), "控制台", font=font_cn(25, "DemiBold"), fill=(228, 242, 255, 235), anchor="lm")
    d.text((x + w - 28, y + 31), "AppDock", font=font_en(23), fill=(130, 186, 235, 190), anchor="rm")
    d.line([(x + 18, y + 60), (x + w - 18, y + 60)], fill=(140, 175, 255, 44), width=2)

    st = tidy_state(t, t_start)
    sched = tidy_schedule(t_start)
    items = st["items"]
    # 目标槽位淡虚线框（未落位的目标格）
    for i in range(6):
        if not st["done"] and not any(m["i"] == i and m["place_end"] <= st["clock"] for m in sched["moves"]):
            gx, gy = grid_pos(STAGE_RECT, *TIDY[i])
            draw_dashed_placeholder(layer, gx, gy, alpha * 0.34)
    # 底部控制台分页/ Dock 区域（真实界面底部预留：分页圆点 + Dock）
    dx, dy = STAGE_GRID_ORIGIN
    gw, gh = GRID_COLS * TILE_W + (GRID_COLS - 1) * GRID_GAP_X, GRID_ROWS * TILE_H + (GRID_ROWS - 1) * GRID_GAP_Y
    d.rounded_rectangle([dx + gw / 2 - 56, y + h - 44, dx + gw / 2 + 56, y + h - 22], 11, fill=(0, 0, 0, 90), outline=(255, 255, 255, 40), width=1)
    d.rounded_rectangle([dx + gw / 2 - 26, y + h - 36, dx + gw / 2 - 4, y + h - 30], 3, fill=(70, 190, 255, 230))
    for k in range(2):
        d.ellipse([dx + gw / 2 + 8 + k * 14, y + h - 36, dx + gw / 2 + 14 + k * 14, y + h - 30], fill=(236, 243, 255, 180))
    labels = ["音乐", "笔记", "终端", "照片", "浏览器", "文件夹"]
    for i, it in enumerate(items):
        if st["done"] or any(m["i"] == i and m["place_end"] <= st["clock"] for m in sched["moves"]):
            gx, gy = it["center"]
            g = Image.new("RGBA", (W, H), (0, 0, 0, 0))
            ImageDraw.Draw(g).ellipse([gx - 70, gy + 46, gx + 70, gy + 86], fill=(82, 228, 244, 86))
            g = g.filter(ImageFilter.GaussianBlur(14))
            layer = Image.alpha_composite(layer, g)
    # 组件绘制
    for i, it in enumerate(items):
        px, py = it["center"]
        sc = it["scale"]
        if abs(it["ty"]) > 0.05:
            sh = Image.new("RGBA", (200, 64), (0, 0, 0, 0))
            ImageDraw.Draw(sh).ellipse([40, 22, 160, 46], fill=(0, 5, 20, int(60 + 50 * abs(it["ty"]) / 24.0)))
            sh = sh.filter(ImageFilter.GaussianBlur(10))
            paste_center(layer, sh, px, py + 78 * sc - it["ty"] * 0.4, alpha=0.9)
        im = make_tile(i, 128)
        paste_center(layer, im, px, py + it["ty"], alpha=1.0, scale=sc, rotate=-it["rot"] * 57.2958)
        d = ImageDraw.Draw(layer)
        for ox, oy in ((-2, 0), (2, 0), (0, -2), (0, 2)):
            d.text((px + ox, py + 94 + oy), labels[i], font=font_cn(22, "Medium"), fill=(4, 10, 28, int(190 * min(1.0, float(sc)))), anchor="mm")
        d.text((px, py + 94), labels[i], font=font_cn(22, "Medium"), fill=(242, 249, 255, 245), anchor="mm")

    if alpha < 0.995:
        r, g, b, a = layer.split()
        a = a.point([int(v * alpha) for v in range(256)])
        layer = Image.merge("RGBA", (r, g, b, a))
    canvas.alpha_composite(layer)

    # 小坞（真实圆形头像 128×128 → 舞台按 1.55× 放大 ≈ 99px 呈现 TidyPet 64 视觉）
    AV_SCALE = 1.55
    if show_pet and st.get("pet") and st.get("pet_pos"):
        action, fi = st["pet"]
        px, py = st["pet_pos"]
        avatar_im = tidy_avatar(action, fi, AV_SCALE)
        pet_layer = Image.new("RGBA", (W, H), (0, 0, 0, 0))
        sh = Image.new("RGBA", (180, 70), (0, 0, 0, 0))
        ImageDraw.Draw(sh).ellipse([40, 24, 140, 52], fill=(0, 6, 22, int(110 * alpha)))
        sh = sh.filter(ImageFilter.GaussianBlur(12))
        paste_center(pet_layer, sh, px, py + 40 * AV_SCALE, alpha=1.0, clip=True)
        paste_center(pet_layer, avatar_im, px, py, alpha=alpha, clip=True)
        # 限制在舞台面板内（避免越出面板边界）
        mask = Image.new("L", (W, H), 0)
        ImageDraw.Draw(mask).rounded_rectangle([x, y, x + w - 1, y + h - 1], 30, fill=255)
        pet_layer.putalpha(Image.composite(pet_layer.getchannel("A"), Image.new("L", (W, H), 0), mask))
        canvas.alpha_composite(pet_layer)

    # 气泡（tidy.rs::bubble：圆角面板 0.54s 淡入淡出，出现在小坞上方）
    if show_pet and st.get("bubble"):
        label, start_clock = st["bubble"]
        op, bs = bubble_state(st["clock"], start_clock)
        if op > 0.01:
            canon_px, canon_py = local_to_screen(*sched["appear"])
            px, py = st["pet_pos"] if st.get("pet_pos") else (canon_px, canon_py)
            font_b = font_cn(int(round(25 * bs)), "SemiBold")
            tw = ImageDraw.Draw(canvas).textlength(label, font=font_b)
            bw = tw + 34.0
            bh = 46.0
            bx = px + 6
            by = py - 60 * AV_SCALE - bh
            ov = Image.new("RGBA", (int(bw) + 4, int(bh) + 4), (0, 0, 0, 0))
            od = ImageDraw.Draw(ov)
            od.rounded_rectangle([1, 1, bw + 1, bh + 1], 14, fill=(14, 26, 56, int(238 * op)), outline=(112, 226, 252, int(150 * op)), width=2)
            od.text((2 + 17, 2 + bh / 2 - 1), label, font=font_b, fill=(240, 249, 255, int(252 * op)), anchor="lm")
            od.polygon([(22, bh), (34, bh), (25, bh + 11)], fill=(14, 26, 56, int(238 * op)))
            canvas.alpha_composite(ov, (int(bx), int(by)))


# ---------------------------------------------------------------- 复用组件
def brand(img: Image.Image, t: float, right_text: str = "小坞 · 桌面整理"):
    paste_center(img, app_icon(54), 168, 92)
    d = ImageDraw.Draw(img)
    d.text((202, 91), "AppDock", font=font_en(36), fill=(243, 250, 255, 245), anchor="lm")
    d.text((362, 93), "v0.2", font=font_mono(22), fill=(132, 224, 247, 230), anchor="lm")
    d.text((W - 110, 93), right_text, font=font_cn(25, "Medium"), fill=(196, 215, 245, 210), anchor="rm")


def draw_side_card(canvas: Image.Image, x: float, y: float, rows: list[tuple[str, str]], w: int = 470, alpha: float = 1.0, h: int = 190):
    """右侧高层短语卡片（不描述制作过程）。"""
    if alpha <= 0.01:
        return
    paste_center(canvas, glass_panel(w, h, 28, fill=(11, 24, 56, 176), border=(130, 190, 255, 80)), x + w / 2, y + h / 2, alpha=alpha)
    dd = ImageDraw.Draw(canvas)
    for k, (head, desc) in enumerate(rows):
        ly = y + 38 + k * 78
        dd.ellipse([x + 30, ly - 5, x + 40, ly + 5], fill=CYAN + (int(245 * alpha),))
        dd.text((x + 54, ly), head, font=font_cn(31, "Bold"), fill=(242, 250, 255, int(245 * alpha)), anchor="lm")
        dd.text((x + 54, ly + 38), desc, font=font_cn(21, "Medium"), fill=(170, 197, 234, int(225 * alpha)), anchor="lm")


# ---------------------------------------------------------------- 场景 1：开场（未来桌面愿景提问）
def render_hook(t: float) -> Image.Image:
    t0, t1 = 0.0, hook_end()
    img = frame_base(t, (150, 110, 255))
    cx0, cy0 = 1490, 600
    draw_rings(img, t, cx0, cy0, alpha=smooth((t - 0.1) / 0.7) * 0.9)
    # 环绕轨道上的 12 个图标：开场散乱漂浮 → 最后 0.8s 有序归位
    rng = np.random.default_rng(4)
    n = 12
    sweep = smooth((t - (hook_end() - 0.95)) / 0.75)
    a = smooth((t - 0.05) / 0.5)
    x = 118
    pill(img, x, 232, "AppDock  ·  未来桌面畅想", fnt=font_cn(30, "Medium"), dot=CYAN, alpha=1.0)
    rise = (1 - ease_out((t - 0.18) / 0.7)) * 44
    gradient_text(img, (x - 4, 318 + rise), "如果桌面", font_cn(124, "Black"), (250, 252, 255), (166, 226, 255), alpha=a)
    rise2 = (1 - ease_out((t - 0.42) / 0.7)) * 44
    gradient_text(img, (x - 4, 482 + rise2), "也有自己的秩序？", font_cn(128, "Black"), (116, 232, 255), (198, 146, 255), alpha=smooth((t - 0.38) / 0.6))
    # 三个愿景词
    for k, (txt, col) in enumerate([("有序", CYAN), ("从容", LAV), ("未来感", PINK)]):
        ka = smooth((t - 0.9 - k * 0.13) / 0.4)
        pill(img, x + k * 206, 772 + (1 - ka) * 18, txt, fnt=font_cn(34, "Bold"), dot=col, alpha=1.0, h=64, pad_x=30)
    # 右侧图标（收束在右侧安全区，避免压住左侧标题）
    for i in range(n):
        ang = i * 2.39996 + rng.uniform(-0.24, 0.24)
        radius = 92 + 205 * math.sqrt((i + 0.5) / n) + rng.uniform(-10, 18)
        mx = cx0 + math.cos(ang) * radius
        my = cy0 + math.sin(ang) * radius * 0.86
        mx = min(1780, max(1240, mx))
        my = min(880, max(340, my))
        gx = cx0 - 186 + (i % 4) * 124
        gy = cy0 - 168 + (i // 4) * 156
        delay = (i % 4) * 0.025 + (i // 4) * 0.03
        p = ease_io((sweep - delay) / (1 - delay))
        px = mx + (gx - mx) * p
        py = my + (gy - my) * p
        px += (1 - sweep) * math.sin(t * (1.3 + i * 0.17) + i) * 9
        py += (1 - sweep) * math.cos(t * (1.1 + i * 0.11) + i * 1.7) * 7
        rot = (1 - p) * (rng.uniform(-24, 24) + math.sin(t * 1.2 + i) * 5)
        pop = smooth((t - 0.25 - i * 0.035) / 0.35)
        # 「有序」阶段：聚拢后保持可见，直到交叉淡化
        vis = pop if sweep < 0.72 else pop
        sc = (0.58 + 0.42 * back_out(pop)) * (0.84 + 0.16 * p)
        tile = make_tile(i, 92)
        sc = sc * (0.92 + 0.08 * (1 - sweep))
        paste_center(img, tile, px, py, alpha=vis, scale=sc, rotate=rot)
    if sweep > 0.5:
        ga = smooth((sweep - 0.5) / 0.4)
        gw, gh = 4 * 124 + 30, 3 * 156 + 32
        gx0, gy0 = cx0 - gw / 2, cy0 - 176
        ov = Image.new("RGBA", (W, H), (0, 0, 0, 0))
        ImageDraw.Draw(ov).rounded_rectangle([gx0, gy0, gx0 + gw, gy0 + gh], 28, outline=(130, 212, 255, int(85 * ga)), width=2, fill=(30, 62, 128, int(28 * ga)))
        img.alpha_composite(ov)
    if 0.0 < sweep < 1.0:
        sx = cx0 - 420 + 840 * sweep
        g = np.zeros((H // 4, W // 4, 4), np.float32)
        yy, xx = np.mgrid[0 : H // 4, 0 : W // 4].astype(np.float32)
        g[..., 0], g[..., 1], g[..., 2] = 120, 232, 255
        g[..., 3] = np.exp(-(((xx - sx / 4) / 16) ** 2)) * np.exp(-(((yy - cy0 / 4) / 115) ** 2)) * 210 * math.sin(sweep * math.pi) ** 0.6
        img.alpha_composite(Image.fromarray(np.clip(g, 0, 255).astype(np.uint8), "RGBA").resize((W, H), Image.Resampling.BILINEAR))
    brand(img, t)
    return img


# ---------------------------------------------------------------- 场景 2：愿景宣言
def render_vision(t: float) -> Image.Image:
    v0 = hook_end()
    v1 = tidy_begin()
    img = frame_base(t, (120, 120, 255))
    u = (t - v0) / max(1e-6, v1 - v0)
    m = hook_end()
    # 中央大字：数字空间（上移，给下方内容与字幕留空间）
    a1 = smooth((t - v0 - 0.06) / 0.42)
    slide = (1 - ease_out((t - v0 - 0.06) / 0.6)) * 50
    gradient_text(img, (W / 2, 262 + slide), "桌面，不只是放下图标。", font_cn(86, "Black"), (250, 252, 255), (166, 226, 255), anchor="ma", alpha=a1)
    a2 = smooth((t - v0 - 0.55) / 0.5)
    gradient_text(img, (W / 2, 384 + (1 - ease_out((t - v0 - 0.55) / 0.7)) * 50), "它是每天都会更新的数字空间。", font_cn(72, "Black"), (116, 232, 255), (198, 146, 255), anchor="ma", alpha=a2)
    # 下方的未来桌面预览：深色玻璃窗 + 真实 AppDock 控制台截图（UI 素材），放在左侧、避开底部居中字幕
    shot_src = Image.open(SHOTS / "home.png").convert("RGBA")
    target_w, target_h = 900, 490
    # 裁出 2880x1800 的上中部（去掉底部任务栏/桌面项密集区，突出小组件与壁纸）
    crop_box = (0, 96, 2880, 1664)
    crop = shot_src.crop(crop_box).resize((target_w, target_h), Image.Resampling.LANCZOS)
    shot = Image.new("RGBA", (target_w, target_h), (0, 0, 0, 0))
    shot.paste(crop, (0, 0), rounded_mask(target_w, target_h, 26))
    border = Image.new("RGBA", (target_w, target_h), (0, 0, 0, 0))
    ImageDraw.Draw(border).rounded_rectangle([0, 0, target_w - 1, target_h - 1], 26, outline=(152, 196, 255, 120), width=2)
    shot = Image.alpha_composite(shot, border)
    sh = Image.new("RGBA", (target_w + 120, target_h + 140), (0, 0, 0, 0))
    ImageDraw.Draw(sh).rounded_rectangle([60, 66, 60 + target_w, 66 + target_h], 32, fill=(0, 0, 0, 150))
    sh = sh.filter(ImageFilter.GaussianBlur(38))
    shot_x, shot_y = 100, 480
    s_in = smooth((t - v0 + 0.25) / 0.55)
    sc_in = 0.94 + 0.06 * ease_out((t - v0 + 0.25) / 0.6)
    paste_center(img, sh, shot_x + target_w / 2, shot_y + target_h / 2 + 10, alpha=s_in)
    paste_center(img, shot, shot_x + target_w / 2, shot_y + target_h / 2, alpha=s_in, scale=sc_in)
    # 右侧：三条未来感短语卡（高层表达）
    rows = [("秩序，会自己回来", "桌面每天更新，小坞主动整理"), ("空间，有呼吸感", "壁纸、光影、图标都刚刚好"), ("节奏，由你定义", "从容或利落，随心切换")]
    for k, (head, desc) in enumerate(rows):
        kk = smooth((t - v0 - 0.45 - k * 0.16) / 0.4)
        draw_side_card(img, 1150, 508 + k * 158, [(head, desc)], w=660, alpha=kk, h=136)
    brand(img, t)
    return img


# ---------------------------------------------------------------- 场景 3：整理舞台（实机录像 + 未来桌面包装）
REAL_VIDEO = OUT / "real" / "tidy_scene_v6.mp4"
_REAL_FRAMES: dict[int, np.ndarray] = {}


def _real_frame(t_src: float) -> Image.Image:
    """读取实机录像（console-tidy 场景，1280×720 源）在 t_src 秒处的帧（RGBA，BGR→RGB）。"""
    import cv2 as _cv

    t_src = clamp(t_src, 0.0, 7.98)
    idx = int(round(t_src * 60))
    if idx not in _REAL_FRAMES:
        cap = _cv.VideoCapture(str(REAL_VIDEO))
        cap.set(_cv.CAP_PROP_POS_FRAMES, idx)
        ok, fr = cap.read()
        cap.release()
        if not ok:
            raise RuntimeError(f"无法读取实机录像帧 {idx}（{REAL_VIDEO}）")
        _REAL_FRAMES[idx] = fr
    fr = _REAL_FRAMES[idx]
    rgb = _cv.cvtColor(fr, _cv.COLOR_BGR2RGB)
    return Image.fromarray(rgb, "RGB").convert("RGBA")


def render_tidy(t: float) -> Image.Image:
    """整理舞台：真实 AppDock 实机录像（小坞 128×128 小头像 + 气泡 + 真实整理动画），
    外层套未来桌面风格的包装（渐变大字、玻璃玻璃边框、气质标签与短语）。"""
    img = frame_base(t, (120, 150, 255))
    brand(img, t)
    b0 = tidy_begin()
    a0 = smooth((t - b0 + 0.14) / 0.34)
    gradient_text(img, (108, 138), "让小坞，整理桌面。", font_cn(62, "Black"), (246, 250, 255), (156, 226, 255), alpha=a0)
    ImageDraw.Draw(img).text((112, 212), "秩序，自然到来。", font=font_cn(30, "Medium"), fill=(188, 209, 242, int(220 * a0)))

    # 实机录像窗口：源 1920×1080 全窗口；裁到内容区（y 58..436，含顶栏下沿、6 张卡片与气泡），
    # 按 1480×440 等比放入卡片 —— 小坞头像约 80px，气泡 / 搬运 / 欢呼 / 离场均在窗口内。
    # 时间对应：录像 0.17s 是乱序态；0.95s 起小坞以气泡出现；1.2~4.4s 搬运；4.5s 欢呼；5.1s 离场。
    # 本段从 b0 开始即播录像（+0.1s 对齐到乱序帧），6s 段长刚好覆盖完整整理并留 0.9s 收束。
    src = _real_frame(t - b0 + 0.1)
    crop_box = (0, 58, 1300, 436)  # 1300×378
    cropped = src.crop(crop_box).resize((1480, 440), Image.Resampling.LANCZOS)
    win_x, win_y = 96, 300
    win = rounded_image(cropped, 1480, 440, 26, border=(150, 196, 255, 150), border_w=2)
    sh = Image.new("RGBA", (1480 + 120, 440 + 140), (0, 0, 0, 0))
    ImageDraw.Draw(sh).rounded_rectangle([60, 66, 60 + 1480, 66 + 440], 34, fill=(0, 0, 0, 150))
    sh = sh.filter(ImageFilter.GaussianBlur(36))
    slide = (1 - ease_out((t - b0) / 0.55)) * 40
    paste_center(img, sh, win_x + 740, win_y + 220 + 10 + slide, alpha=a0)
    paste_center(img, win, win_x + 740, win_y + 220 + slide, alpha=a0)

    # 右上气质短语（不与实机窗口重叠）
    pill(img, W - 44, 178, "BEAUTIFUL DESKTOP", fnt=font_en(23), bg=(14, 34, 72, 120), border=(130, 205, 255, 72), pad_x=20, h=44, alpha=a0, anchor="r", dot=CYAN)
    tip_x, tip_y = 1474, 262
    paste_center(img, glass_panel(344, 120, 24, fill=(11, 24, 56, 176), border=(130, 190, 255, 80)), tip_x + 172, tip_y + 60, alpha=a0)
    dd = ImageDraw.Draw(img)
    dd.ellipse([tip_x + 24, tip_y + 30, tip_x + 34, tip_y + 40], fill=CYAN + (int(245 * a0),))
    dd.text((tip_x + 46, tip_y + 35), "桌面，回归秩序", font=font_cn(28, "Bold"), fill=(242, 250, 255, int(245 * a0)), anchor="lm")
    dd.text((tip_x + 46, tip_y + 78), "小坞接过整理", font=font_cn(21, "Medium"), fill=(170, 197, 234, int(225 * a0)), anchor="lm")

    # 底部一行说明（真实 AppDock 实机画面）
    ImageDraw.Draw(img).text((112, 770), "AppDock 实机画面 · 小坞逐个搬运桌面组件", font=font_cn(22, "Medium"), fill=(150, 186, 235, int(200 * a0)))
    return img


# ---------------------------------------------------------------- 场景 4：节奏（设置）——保留 UI 交互，简化说明
def render_feature(t: float) -> Image.Image:
    img = frame_base(t, (160, 110, 230))
    brand(img, t)
    t0, t1 = feature_begin(), feature_end()
    u = (t - t0) / max(1e-6, t1 - t0)
    gradient_text(img, (W / 2, 150), "早晚不同，节奏由你。", font_cn(72, "Black"), (247, 251, 255), (178, 214, 255), anchor="ma", alpha=smooth(u / 0.12))
    ImageDraw.Draw(img).text((W / 2, 250), "小坞浮窗 · 整理手感自由掌握", font=font_cn(29, "Medium"), fill=(185, 207, 242, 225), anchor="ma")
    # 左：小坞浮窗
    px, py, pw, ph = 170, 330, 438, 548
    fa = smooth(u / 0.12)
    slide = (1 - ease_out(u / 0.16)) * 40
    x = px + slide
    paste_center(img, glass_panel(pw, ph, 30, fill=(11, 22, 52, 205), border=(126, 195, 255, 100)), x + pw / 2, py + ph / 2, alpha=fa)
    d = ImageDraw.Draw(img)
    d.rounded_rectangle([x + 22, py + 20, x + 70, py + 64], 12, fill=(54, 122, 244, 240))
    d.ellipse([x + 34, py + 32, x + 58, py + 52], outline=(255, 255, 255, 235), width=3)
    d.text((x + 84, py + 42), "小坞", font=font_cn(34, "Bold"), fill=(244, 250, 255, 245), anchor="lm")
    d.text((x + pw - 28, py + 42), "OpenCode · ACP", font=font_mono(21), fill=(122, 200, 236, 220), anchor="rm")
    d.line([(x + 20, py + 82), (x + pw - 20, py + 82)], fill=(140, 175, 255, 52), width=2)
    bub = "整理一下桌面吧。"
    bw = d.textlength(bub, font=font_cn(27, "Medium"))
    d.rounded_rectangle([x + 28, py + 112, x + 28 + bw + 44, py + 168], 20, fill=(42, 96, 200, 205), outline=(126, 190, 255, 145), width=2)
    d.text((x + 50, py + 140), bub, font=font_cn(27, "Medium"), fill=(242, 250, 255, 245), anchor="lm")
    paste_center(img, avatar_frame("carry", 0, 128), x + 66, py + 224, scale=0.64)
    d.text((x + 110, py + 216), "秩序，来了。", font=font_cn(27, "SemiBold"), fill=(208, 231, 255, 235), anchor="lm")
    d.rounded_rectangle([x + 104, py + 240, x + 364, py + 252], 6, fill=(120, 185, 255, 38))
    pr = ease_io((u - 0.12) / 0.48)
    d.rounded_rectangle([x + 104, py + 240, x + 104 + 260 * pr, py + 252], 6, fill=CYAN)
    # 齿轮高亮
    btns_y = py + ph - 88
    for k, lab in enumerate(["新会话", "设置", "缩放", "关闭"]):
        bx = x + 26 + k * 98
        sel = k == 1
        if sel:
            pulse = 0.5 + 0.5 * math.sin((t - t0) * 6.0)
            d.rounded_rectangle([bx - 4, btns_y - 4, bx + 84, btns_y + 68], 16, fill=(24, 70, 136, 220), outline=(112, 234, 255, int(190 + 60 * pulse)), width=3)
        d.text((bx + 40, btns_y + 24), lab, font=font_cn(22, "Medium"), fill=(236, 248, 255, 245) if sel else (166, 190, 224, 210), anchor="mm")
    # 右：设置卡（真实功能：开关 + 三档）
    sx, sy, sw, sh = 690, 330, 1080, 548
    fa2 = smooth((u - 0.06) / 0.16)
    slide2 = (1 - ease_out((u - 0.06) / 0.2)) * 56
    y2 = sy + slide2
    paste_center(img, glass_panel(sw, sh, 30, fill=(12, 23, 54, 204), border=(140, 186, 255, 108)), sx + sw / 2, y2 + sh / 2, alpha=fa2)
    d = ImageDraw.Draw(img)
    d.text((sx + 42, y2 + 52), "小坞专属设置", font=font_cn(39, "Bold"), fill=(246, 251, 255, 245), anchor="lm")
    d.text((sx + sw - 42, y2 + 52), "XIAOWU · SETTINGS", font=font_mono(22), fill=(112, 202, 240, 205), anchor="rm")
    d.line([(sx + 36, y2 + 90), (sx + sw - 36, y2 + 90)], fill=(140, 175, 255, 55), width=2)
    row_y = y2 + 150
    d.text((sx + 46, row_y), "整理桌面动画", font=font_cn(34, "Bold"), fill=(240, 249, 255, 245), anchor="ls")
    d.text((sx + 46, row_y + 52), "开启后，整理桌面时由小坞逐件搬运", font=font_cn(24, "Regular"), fill=(166, 192, 230, 225), anchor="ls")
    on = u > 0.14
    sw_x, sw_y = sx + sw - 160, row_y - 12
    d.rounded_rectangle([sw_x, sw_y, sw_x + 104, sw_y + 52], 26, fill=(38, 126, 224, 235) if on else (56, 70, 102, 220), outline=(132, 228, 255, 200) if on else (120, 140, 180, 150), width=2)
    knob = (sw_x + 26) + (48 * ease_out((u - 0.14) / 0.2) if u > 0.14 else 0)
    d.ellipse([knob, sw_y + 7, knob + 38, sw_y + 45], fill=(250, 253, 255, 250))
    d.line([(sx + 46, y2 + 254), (sx + sw - 46, y2 + 254)], fill=(140, 175, 255, 46), width=2)
    d.text((sx + 46, y2 + 302), "整理动画速度", font=font_cn(34, "Bold"), fill=(240, 249, 255, 245), anchor="ls")
    speeds = ["慢速", "标准", "快速"]
    hl = int(min(2, max(0, (u - 0.30) / 0.11)))
    for k, name in enumerate(speeds):
        bx = sx + 46 + k * 332
        by = y2 + 336
        active = k == hl and u > 0.28
        bx_fill = (20, 64, 130, 225) if active else (22, 37, 70, 190)
        bd = (112, 232, 255, 235) if active else (126, 158, 214, 110)
        d.rounded_rectangle([bx, by, bx + 310, by + 112], 22, fill=bx_fill, outline=bd, width=3 if active else 2)
        d.text((bx + 28, by + 34), name, font=font_cn(34, "Bold") if active else font_cn(34, "Medium"), fill=(244, 251, 255, 245) if active else (190, 210, 240, 230), anchor="lm")
        d.text((bx + 28, by + 82), ["慢慢来", "刚刚好", "雷厉风行"][k], font=font_cn(22, "Regular"), fill=(140, 226, 250, 230) if active else (144, 168, 206, 215), anchor="lm")
        if active:
            d.ellipse([bx + 262, by + 24, bx + 292, by + 50], fill=CYAN)
            d.line([(bx + 270, by + 37), (bx + 277, by + 44), (bx + 286, by + 30)], fill=(8, 22, 44, 245), width=4, joint="curve")
    d.text((sx + 46, y2 + 494), "系统「减少动画」时自动禁用", font=font_cn(22, "Regular"), fill=(148, 177, 220, 220), anchor="lm")
    d.line([(px + pw + 26 + slide, py + 354), (sx - 30, y2 + 380)], fill=(110, 226, 252, 160), width=3)
    d.ellipse([px + pw + 18 + slide, py + 346, px + pw + 34 + slide, py + 362], fill=(140, 238, 255, 230))
    return img


# ---------------------------------------------------------------- 场景 5：片尾
def render_ending(t: float) -> Image.Image:
    img = frame_base(t, (100, 130, 250))
    t0 = feature_end()
    u = (t - t0) / max(1e-6, DATA["duration"] - t0)
    x = 150
    a = smooth(u / 0.10)
    paste_center(img, avatar_frame("cheer", 1, 128), x + 66, 168, alpha=a, scale=1.0)
    gradient_text(img, (x + 150, 106), "AppDock", font_en(118), (250, 252, 255), (156, 224, 255), alpha=a)
    pill(img, x + 154, 250, "桌面整理 · 把秩序交给小坞", fnt=font_cn(30, "Medium"), dot=CYAN, alpha=smooth((u - 0.06) / 0.14))
    cy = 520
    r2 = (1 - ease_out(smooth((u - 0.16) / 0.22))) * 40
    paste_center(img, glass_panel(1160, 152, 30, fill=(9, 22, 52, 222), border=(112, 196, 255, 140)), x + 580, cy + r2, alpha=smooth((u - 0.16) / 0.22))
    d = ImageDraw.Draw(img)
    d.text((x + 42, cy - 28 + r2), "GitHub", font=font_en(28), fill=(125, 206, 248, 235), anchor="lm")
    d.text((x + 40, cy + 28 + r2), "github.com/EasyGame-Vac/appdock", font=font_en(46), fill=(244, 251, 255, 248), anchor="lm")
    star_u = (u - 0.44) / 0.18
    sx0, sy0, sbw, sbh = x + 876, cy - 48 + r2, 252, 96
    vx0, vy0, vx1, vy1 = sx0, sy0, sx0 + sbw, sy0 + sbh
    if star_u > 0:
        pop = back_out(min(1, star_u))
        pressed = 1.0 - 0.05 * math.sin(min(1, star_u * 1.7) * math.pi)
        w2, h2 = sbw * pop * pressed, sbh * pop * pressed
        vx0, vy0 = sx0 + (sbw - w2) / 2, sy0 + (sbh - h2) / 2
        vx1, vy1 = sx0 + (sbw + w2) / 2, sy0 + (sbh + h2) / 2
    d.rounded_rectangle([vx0, vy0, vx1, vy1], 24, fill=(255, 190, 72, 248), outline=(255, 236, 186, 190), width=2)
    st_on = star_u > 0.8
    d.text(((vx0 + vx1) / 2, (vy0 + vy1) / 2 - 2), "★  已 Star" if st_on else "☆  Star", font=font_cn(37, "Bold"), fill=(46, 27, 6, 252), anchor="mm")
    if star_u > 0.9:
        rng = np.random.default_rng(5)
        for k in range(9):
            ang = -math.pi / 2 + (k - 4) * 0.36 + rng.uniform(-0.08, 0.08)
            dist = 70 + 62 * ease_out((star_u - 0.9) * 4)
            px_ = (sx0 + sbw / 2) + math.cos(ang) * dist
            py_ = sy0 + 20 + math.sin(ang) * dist * 0.85
            aa_ = max(0.0, 1 - (star_u - 0.9) * 1.3)
            d.ellipse([px_ - 4, py_ - 4, px_ + 4, py_ + 4], fill=(255, 226, 140, int(240 * aa_)))
    aa = smooth((u - 0.5) / 0.16)
    chip = ["Rust + Rune 原生 GPU", "Windows 10 / 11", "开源免费"]
    cx = x + 10
    for k, txt in enumerate(chip):
        w = pill(img, cx, 650 + (1 - aa) * 14, txt, fnt=font_cn(28, "Medium"), alpha=aa, h=56, pad_x=24, dot=[CYAN, LAV, PINK][k])
        cx += w + 16
    ImageDraw.Draw(img).text((x + 12, 760), "去 GitHub 点个 Star，一起把桌面带向未来。", font=font_cn(29, "Medium"), fill=(188, 211, 245, int(235 * aa)), anchor="lm")
    rx, ry = 1530, 590
    pa = back_out(smooth(u / 0.2))
    if pa > 0.02:
        halo = Image.new("RGBA", (760, 760), (0, 0, 0, 0))
        hd = ImageDraw.Draw(halo)
        hd.ellipse([70, 70, 690, 690], fill=(88, 118, 255, 62), outline=(120, 224, 255, 110), width=3)
        hd.ellipse([150, 150, 610, 610], outline=(166, 194, 255, 66), width=2)
        halo = halo.filter(ImageFilter.GaussianBlur(1.5))
        paste_center(img, halo, rx, ry, alpha=min(1, pa))
        wf = wave_sprite(int(t * 6.0) % 4, 1.72)
        bob = math.sin(t * 2.3) * 8
        paste_center(img, wf, rx + 30 * pa, ry + bob + 34, alpha=min(1, pa), scale=0.66 * (0.82 + 0.18 * pa), clip=True)
    return img


# ---------------------------------------------------------------- 时间轴 / 合成
def _lines() -> dict:
    return {l["id"]: l for l in DATA["lines"]}


def hook_end() -> float:
    return _lines()["vision"]["start"] - 0.12


def tidy_begin() -> float:
    return _lines()["tidy"]["start"] - 0.12


def feature_begin() -> float:
    return _lines()["feature"]["start"] - 0.12


def feature_end() -> float:
    return _lines()["end"]["start"] - 0.12


def init_data():
    global DATA, TIDY_START
    DATA = build.build_timeline()
    TIDY_START = tidy_begin() + 0.1


init_data()
SEGMENTS = [
    ("hook", 0.0, hook_end(), render_hook),
    ("vision", hook_end(), tidy_begin(), render_vision),
    ("tidy", tidy_begin(), feature_begin(), render_tidy),
    ("feature", feature_begin(), feature_end(), render_feature),
    ("ending", feature_end(), DATA["duration"], render_ending),
]


def _segment_index(t: float) -> int:
    idx = 0
    for i, (_, a, b, _) in enumerate(SEGMENTS):
        if a <= t < b:
            idx = i
    if t >= SEGMENTS[-1][2]:
        idx = len(SEGMENTS) - 1
    return idx


def render_frame(t: float) -> np.ndarray:
    idx = _segment_index(t)
    name, a, b, fn = SEGMENTS[idx]
    frame = fn(t)
    half = XFADE / 2
    if idx + 1 < len(SEGMENTS) and t >= b - half:
        nname, na, nb, nfn = SEGMENTS[idx + 1]
        alpha = smooth((t - (b - half)) / XFADE)
        frame = Image.blend(frame, nfn(t), alpha)
    elif idx > 0 and t < a + half:
        pname, pa, pb, pfn = SEGMENTS[idx - 1]
        alpha = smooth((t - (a - half)) / XFADE)
        frame = Image.blend(pfn(t), frame, alpha)
    add_captions(frame, t)
    return cv2.cvtColor(np.asarray(frame.convert("RGB")), cv2.COLOR_RGB2BGR)


def add_captions(frame: Image.Image, t: float):
    if t >= feature_end() - 0.02:
        return
    active = None
    for ln in DATA["lines"]:
        for ch in ln["chunks"]:
            if ch["start"] - 0.04 <= t <= ch["end"] - 0.02:
                active = ch
                break
        if active:
            break
    if not active:
        return
    text = active["text"]
    fnt = font_cn(44, "Bold")
    tw = ImageDraw.Draw(frame).textlength(text, font=fnt)
    cx, cy = W / 2, 1000
    pad_x, h = 38, 78
    x0, y0, x1, y1 = cx - tw / 2 - pad_x, cy - h / 2, cx + tw / 2 + pad_x, cy + h / 2
    shadow = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    ImageDraw.Draw(shadow).rounded_rectangle([x0, y0 + 4, x1, y1 + 8], 26, fill=(0, 0, 0, 110))
    shadow = shadow.filter(ImageFilter.GaussianBlur(12))
    frame.alpha_composite(shadow)
    ov = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    od = ImageDraw.Draw(ov)
    od.rounded_rectangle([x0, y0, x1, y1], 26, fill=(8, 16, 38, 188), outline=(130, 190, 255, 62), width=2)
    od.text((cx, cy - 2), text, font=fnt, fill=(248, 252, 255, 250), anchor="mm")
    frame.alpha_composite(ov)


def encode_video(start_frame: int = 0, end_frame: int | None = None, out: Path | None = None, with_audio: bool = True):
    total = int(round(DATA["duration"] * FPS)) if end_frame is None else end_frame
    out = out or Raw / "video.mp4"
    cmd = [
        FFMPEG, "-hide_banner", "-loglevel", "error", "-y",
        "-f", "rawvideo", "-pix_fmt", "bgr24", "-s", f"{W}x{H}", "-r", str(FPS), "-i", "-",
    ]
    full = with_audio and start_frame == 0 and end_frame is None
    if full:
        cmd += ["-i", str(build.AUDIO / "mix.wav")]
    cmd += ["-c:v", "libx264", "-preset", "slow", "-crf", "16", "-pix_fmt", "yuv420p", "-movflags", "+faststart"]
    if full:
        cmd += ["-c:a", "aac", "-b:a", "192k", "-ar", str(SR), "-ac", "2", "-shortest"]
    cmd += [str(out)]
    proc = subprocess.Popen(cmd, stdin=subprocess.PIPE)
    for i in range(start_frame, total):
        t = i / FPS
        proc.stdin.write(render_frame(t).tobytes())
        if (i - start_frame) % 150 == 0:
            print(f"frame {i}/{total} ({(i - start_frame) / FPS:.1f}s)", flush=True)
    proc.stdin.close()
    rc = proc.wait()
    if rc:
        raise RuntimeError("encode failed")
    return out


if __name__ == "__main__":
    cmd = sys.argv[1] if len(sys.argv) > 1 else "preview"
    if cmd == "preview":
        times = [float(x) for x in sys.argv[2:]] or [0.9, 2.4, 3.4, 5.0, 6.6, 8.2, 9.6, 12.2, 13.6, 15.4, 17.2, 20.4, 24.6, 28.0]
        imgs = []
        for t in times:
            fr = render_frame(t)
            cv2.putText(fr, f"{t:.2f}s", (20, 46), cv2.FONT_HERSHEY_SIMPLEX, 1.2, (0, 255, 255), 3)
            imgs.append(fr)
        cols = 2
        rows = (len(imgs) + cols - 1) // cols
        thumbs = [cv2.resize(im, (960, 540), interpolation=cv2.INTER_AREA) for im in imgs]
        while len(thumbs) < rows * cols:
            thumbs.append(np.zeros_like(thumbs[0]))
        grid = np.vstack([np.hstack(thumbs[r * cols : (r + 1) * cols]) for r in range(rows)])
        outp = Raw / "sheet_vision.jpg"
        cv2.imwrite(str(outp), grid, [cv2.IMWRITE_JPEG_QUALITY, 90])
        print(outp)
    elif cmd == "all":
        out = encode_video(0, None, OUT / "appdock_tidy_promo_1080p.mp4", with_audio=True)
        print("final:", out, f"{(out.stat().st_size / 1024 / 1024):.2f} MB")
    elif cmd == "clip":
        encode_video(int(sys.argv[2]), int(sys.argv[3]), Path(sys.argv[4]), with_audio=False)
