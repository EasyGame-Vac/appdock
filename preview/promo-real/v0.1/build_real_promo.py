"""AppDock 小坞整理桌面 · 真实实机录屏版宣传短片（16 秒 / 1080p）

输入：real/appdock_real_recording.mp4（用户提供的真实 AppDock 桌面录制，9.7s）
输出：appdock_real_promo_1080p.mp4（1920x1080 / 30fps / 16.0s / H.264 + AAC）
      subtitles.srt / timeline.json / cover_16x9.png

构建（仓库根目录）：
    python preview/promo-real/v0.1/build_real_promo.py

说明：配音复用 preview/promo-tidy/v0.1/dialog 中已有的 edge-tts 文案音频
（hook / tidy / end），配乐复用 build.py 的合成配乐函数，无第三方版权素材。
录屏中原有的录制控制条与调试提示条由底部字幕条完整遮盖。
"""
from __future__ import annotations

import json
import math
import shutil
import subprocess
import sys
import tempfile
import wave
from pathlib import Path

import cv2
import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

OUT = Path(__file__).resolve().parent
ROOT = OUT.parents[2]
SRC = OUT / "real" / "appdock_real_recording.mp4"
TIDY = ROOT / "preview" / "promo-tidy" / "v0.1"
sys.path.insert(0, str(TIDY))

import build as old_build  # noqa: E402
import render_scenes as rs  # noqa: E402
from build import FFMPEG, SR  # noqa: E402

W, H, FPS = 1920, 1080, 30
DURATION = 16.0
REAL_H = 1030  # 1916x1028 等比缩放到 1920x1030，贴顶
BAR_Y = 880  # 880 起不透明，完整遮住源录制中的调试 toast（约 y=884..952）与控制条

# 音频时间轴（与配音实际长度匹配）
LINE_STARTS = {"hook": 0.22, "tidy": 3.44, "end": 9.12}
CAPTIONS = [
    (0.22, 1.22, "如果桌面"),
    (1.22, 3.30, "也能有自己的秩序？"),
    (3.44, 5.49, "让小坞接过整理"),
    (5.49, 7.88, "桌面自己回到秩序"),
    (9.12, 10.72, "AppDock 开源免费"),
    (10.72, 12.67, "GitHub 搜索 EasyGame-Vac/appdock"),
    (12.67, 15.50, "一起把桌面，带向未来"),
]
# 真实录屏切点：0.0-0.65 展示整理前桌面；随后淡入 2.56-9.65 的真实整理动画（约 0.92x 速度）
SRC_A_END = 0.65
SRC_B_START = 2.56
SRC_B_END = 9.65
REAL_SPEED = 0.92
XFADE = 0.40
B_START_T = SRC_A_END
B_FULL_T = B_START_T + XFADE
B_END_T = B_START_T + (SRC_B_END - SRC_B_START) / REAL_SPEED
REAL_END_T = B_END_T + 0.35
OUTRO_START = 8.80
OUTRO_FULL = OUTRO_START + XFADE

FONT_SC = "C:/Windows/Fonts/NotoSansSC-VF.ttf"
FONT_EN = "C:/Windows/Fonts/segoeuib.ttf"
FONT_MONO = "C:/Windows/Fonts/consolab.ttf"
ICON = ROOT / "assets" / "icon.png"
WAVE_FRAMES = [Image.open(ROOT / "assets" / f"xiaowu-wave-{i}.png").convert("RGBA") for i in range(4)]


def clamp(x: float, a: float = 0.0, b: float = 1.0) -> float:
    return max(a, min(b, x))


def smooth(x: float) -> float:
    x = clamp(x)
    return x * x * (3 - 2 * x)


def ease_out(x: float) -> float:
    x = clamp(x)
    return 1 - (1 - x) ** 3


def font_sc(size: int, weight: str = "Bold") -> ImageFont.FreeTypeFont:
    f = ImageFont.truetype(FONT_SC, size)
    try:
        f.set_variation_by_name(weight)
    except Exception:
        pass
    return f


def font_en(size: int) -> ImageFont.FreeTypeFont:
    return ImageFont.truetype(FONT_EN, size)


def font_mono(size: int) -> ImageFont.FreeTypeFont:
    return ImageFont.truetype(FONT_MONO, size)


# ---------------------------------------------------------------- 音频
def make_audio() -> Path:
    import scipy.signal as sig

    audio_dir = OUT / "audio"
    audio_dir.mkdir(parents=True, exist_ok=True)
    n = int(round(DURATION * SR))
    t = np.arange(n, dtype=np.float64) / SR
    vocal = np.zeros(n, dtype=np.float64)
    for line_id, start in LINE_STARTS.items():
        sr, x = old_build.parse_aac_or_wav(TIDY / "dialog" / f"{line_id}.wav")
        lead, tail = old_build.speech_window(line_id)
        seg = x[int(lead * sr) : min(len(x), int((tail + 0.10) * sr))].astype(np.float64)
        f = min(int(0.004 * SR), len(seg) // 4)
        if f > 0:
            seg[:f] *= np.linspace(0, 1, f)
            seg[-f:] *= np.linspace(1, 0, f)
        i = int(round(start * SR))
        j = min(n, i + len(seg))
        vocal[i:j] += seg[: j - i]
    sos_vp = sig.butter(2, 90, btype="highpass", fs=SR, output="sos")
    vocal = sig.sosfilt(sos_vp, vocal)
    vocal = np.tanh(vocal * 1.25) / 1.25

    lines = [{"start": s, "end": s + 1.0} for s in LINE_STARTS.values()]
    music = old_build.synth_bed(DURATION, lines, bed_only=True).astype(np.float64)
    env = np.abs(vocal)
    sos_env = sig.butter(2, 5.0, btype="lowpass", fs=SR, output="sos")
    env = np.clip(sig.sosfilt(sos_env, env), 0, 1)
    env = np.clip(env * 12.0, 0, 1)
    env = np.clip(sig.sosfilt(sos_env, env), 0, 1)
    duck = 1.0 - 0.42 * env
    mix = vocal * 0.92 + music * duck * 0.30
    mix = np.tanh(mix * 1.05)
    target_rms = 0.112
    mix *= target_rms / max(1e-6, float(np.sqrt(np.mean(mix**2))))
    peak = float(np.max(np.abs(mix)))
    if peak > 0.89:
        mix = np.tanh(mix * 1.02) * (0.89 / np.tanh(1.02))
    # 淡入淡出
    mix *= np.clip(t / 0.25, 0, 1) * np.clip((DURATION - t) / 0.55, 0, 1)
    delay_s = int(0.006 * SR)
    left = mix
    right = np.concatenate([np.zeros(delay_s), mix[:-delay_s]])
    side = (left - right) * 0.12
    stereo = np.clip(np.stack([left + side, right - side], axis=1), -1, 1).astype(np.float32)
    pcm = (stereo * 32767.0).astype("<i2")
    wav_path = audio_dir / "mix.wav"
    with wave.open(str(wav_path), "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(SR)
        w.writeframes(pcm.tobytes())
    return wav_path


# ---------------------------------------------------------------- 真实录屏帧
def extract_source_frames(cache_dir: Path) -> tuple[list[Path], float]:
    cache_dir.mkdir(parents=True, exist_ok=True)
    cap = cv2.VideoCapture(str(SRC))
    if not cap.isOpened():
        raise RuntimeError(f"cannot open {SRC}")
    fps = cap.get(cv2.CAP_PROP_FPS) or 30.0
    paths: list[Path] = []
    idx = 0
    while True:
        ok, frame = cap.read()
        if not ok:
            break
        f = cv2.resize(frame, (W, REAL_H), interpolation=cv2.INTER_AREA if frame.shape[1] > W else cv2.INTER_LINEAR)
        p = cache_dir / f"f_{idx:04d}.jpg"
        cv2.imwrite(str(p), f, [int(cv2.IMWRITE_JPEG_QUALITY), 95])
        paths.append(p)
        idx += 1
    cap.release()
    if not paths:
        raise RuntimeError("no frames decoded from source recording")
    return paths, fps


def source_img(paths: list[Path], fps: float, t_src: float) -> Image.Image:
    i = int(round(clamp(t_src, 0, (len(paths) - 1) / fps) * fps))
    i = max(0, min(len(paths) - 1, i))
    return Image.open(paths[i]).convert("RGB")


def real_frame(paths: list[Path], fps: float, t: float) -> Image.Image:
    """返回 1920x1080 真实录屏合成帧（尚未叠加字幕条/品牌层）。"""
    canvas = Image.new("RGB", (W, H), (7, 12, 28))
    if t < B_START_T:
        src_t = min(t, SRC_A_END)
        canvas.paste(source_img(paths, fps, src_t), (0, 0))
    elif t < B_FULL_T:
        u = smooth((t - B_START_T) / XFADE)
        a = source_img(paths, fps, SRC_A_END)
        b_src = SRC_B_START + (t - B_START_T) * REAL_SPEED
        b = source_img(paths, fps, b_src)
        canvas.paste(Image.blend(a, b, u), (0, 0))
    elif t <= REAL_END_T:
        src_t = SRC_B_START + (min(t, B_END_T) - B_START_T) * REAL_SPEED
        src_t = min(src_t, SRC_B_END)
        canvas.paste(source_img(paths, fps, src_t), (0, 0))
    else:
        canvas.paste(source_img(paths, fps, SRC_B_END), (0, 0))
    return canvas


# ---------------------------------------------------------------- 叠加层
def draw_bottom_bar(img: Image.Image, t: float, caption: str | None, alpha: float = 1.0) -> None:
    """底部字幕条：从 820 渐入，880 起不透明，完整遮盖录制条与调试 toast。"""
    top = BAR_Y - 60  # 820
    grad = Image.new("RGBA", (W, H - top), (0, 0, 0, 0))
    d = ImageDraw.Draw(grad)
    # 820..880 渐变（相对 820 行 0..60）
    for y in range(60):
        a = int(255 * (y / 60) ** 1.6)
        d.line([(0, y), (W, y)], fill=(7, 12, 28, a))
    d.rectangle([0, 60, W, H - top], fill=(7, 12, 28, 255))
    # 顶部细线
    d.line([(0, 60), (W, 60)], fill=(120, 200, 255, 80), width=2)
    if alpha < 1.0:
        r, g, b, a = grad.split()
        a = a.point(lambda v: int(v * alpha))
        grad = Image.merge("RGBA", (r, g, b, a))
    img.alpha_composite(grad, (0, top))

    # 左侧品牌
    try:
        icon = Image.open(ICON).convert("RGBA").resize((46, 46), Image.Resampling.LANCZOS)
        icon.putalpha(round_mask(46, 46, 12).point(lambda v: int(v * alpha)))
        img.alpha_composite(icon, (64, 984))
    except Exception:
        pass
    d = ImageDraw.Draw(img)
    brand = "AppDock"
    brand_font = font_en(30)
    d.text((124, 984), brand, font=brand_font, fill=(244, 249, 255, int(255 * alpha)))
    bw = d.textlength(brand, font=brand_font)
    d.text((124 + bw + 16, 990), "真实实机演示", font=font_sc(24, "Medium"), fill=(148, 178, 215, int(235 * alpha)))

    # 居中字幕
    if caption and alpha > 0.01:
        f = font_sc(46, "Bold")
        bbox = d.textbbox((0, 0), caption, font=f)
        tw = bbox[2] - bbox[0]
        x = (W - tw) / 2
        y = 966 - bbox[1] + 8
        # 阴影 + 主文字
        d.text((x + 2, y + 3), caption, font=f, fill=(0, 0, 0, int(120 * alpha)))
        d.text((x, y), caption, font=f, fill=(255, 255, 255, int(255 * alpha)))


def top_badge(img: Image.Image, t: float) -> None:
    if not (0.25 <= t <= OUTRO_START + 0.15):
        return
    a = smooth((t - 0.25) / 0.35) * smooth((OUTRO_START + 0.15 - t) / 0.35)
    if a <= 0.01:
        return
    ov = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    d = ImageDraw.Draw(ov)
    text = "真实桌面 · 小坞整理"
    f = font_sc(26, "Bold")
    tw = d.textlength(text, font=f)
    x0, y0, w, h = 36, 68, int(tw + 76), 54
    d.rounded_rectangle([x0, y0, x0 + w, y0 + h], radius=27, fill=(10, 22, 48, int(185 * a)), outline=(120, 210, 255, int(110 * a)), width=2)
    d.ellipse([x0 + 24, y0 + 21, x0 + 36, y0 + 33], fill=(81, 228, 244, int(255 * a)))
    d.text((x0 + 48, y0 + 9), text, font=f, fill=(235, 247, 255, int(245 * a)))
    img.alpha_composite(ov)


def round_mask(w: int, h: int, r: int) -> Image.Image:
    m = Image.new("L", (w, h), 0)
    ImageDraw.Draw(m).rounded_rectangle([0, 0, w - 1, h - 1], radius=r, fill=255)
    return m


def outro_frame(t: float) -> Image.Image:
    """片尾：品牌 + GitHub 仓库卡片 + 小坞挥手。返回 RGBA 1920x1080。"""
    base = rs.frame_base(t, tint=(90, 190, 255)).convert("RGBA")
    rs.draw_rings(base, t, W * 0.74, H * 0.48, 0.75)
    d = ImageDraw.Draw(base)
    lt = t - OUTRO_START
    reveal = smooth(lt / 0.5)

    # 左侧品牌区
    ix, iy = 180, 220
    icon = Image.open(ICON).convert("RGBA").resize((132, 132), Image.Resampling.LANCZOS)
    icon.putalpha(round_mask(132, 132, 34).point(lambda v: int(v * reveal)))
    # icon 光晕
    glow = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    gd = ImageDraw.Draw(glow)
    gd.ellipse([ix - 60, iy - 50, ix + 190, iy + 200], fill=(80, 200, 255, int(38 * reveal)))
    glow = glow.filter(ImageFilter.GaussianBlur(42))
    base = Image.alpha_composite(base, glow)
    base.alpha_composite(icon, (ix, iy))
    d = ImageDraw.Draw(base)
    ty = iy + 172
    d.text((ix, ty), "AppDock", font=font_en(112), fill=(244, 249, 255, int(255 * reveal)))
    d.text((ix + 4, ty + 132), "小坞整理桌面", font=font_sc(54, "Bold"), fill=(160, 224, 255, int(248 * reveal)))
    d.text((ix + 4, ty + 210), "开源免费 · 专注 Windows 桌面整理", font=font_sc(28, "Medium"), fill=(176, 196, 228, int(230 * reveal)))

    # GitHub 仓库卡片
    cx, cy, cw, ch = ix, 680, 980, 190
    card_a = smooth((lt - 0.35) / 0.45)
    slide = (1 - ease_out(clamp((lt - 0.35) / 0.45))) * 36
    card = Image.new("RGBA", (cw, ch), (0, 0, 0, 0))
    cd = ImageDraw.Draw(card)
    cd.rounded_rectangle([0, 0, cw - 1, ch - 1], radius=34, fill=(13, 24, 52, int(205 * card_a)), outline=(125, 178, 255, int(105 * card_a)), width=2)
    # github 圆标
    cd.rounded_rectangle([32, 42, 138, 148], radius=28, fill=(22, 36, 70, int(230 * card_a)), outline=(130, 200, 255, int(80 * card_a)), width=2)
    cd.text((55, 52), "</>", font=font_mono(30), fill=(120, 228, 255, int(245 * card_a)))
    cd.text((170, 34), "GitHub · 开源仓库", font=font_sc(28, "Medium"), fill=(148, 190, 238, int(235 * card_a)))
    cd.text((170, 78), "EasyGame-Vac/appdock", font=font_en(46), fill=(246, 251, 255, int(255 * card_a)))
    cd.text((170, 140), "欢迎 Star · 一起把桌面带向未来", font=font_sc(25, "Medium"), fill=(156, 180, 214, int(225 * card_a)))
    # Star 按钮
    star_a = smooth((lt - 0.85) / 0.35)
    if star_a > 0.01:
        sx, sy, sw, sh = cw - 182, 66, 138, 58
        cd.rounded_rectangle([sx, sy, sx + sw, sy + sh], radius=29, fill=(250, 204, 72, int(235 * star_a)), outline=(255, 232, 150, int(180 * star_a)), width=2)
        cd.text((sx + 34, sy + 11), "★ Star", font=font_sc(25, "Bold"), fill=(32, 26, 8, int(255 * star_a)))
    card.putalpha(card.getchannel("A").point(lambda v: int(v * card_a)))
    base.alpha_composite(card, (cx, int(cy + slide)))

    # 右侧小坞挥手
    wf = WAVE_FRAMES[int((t * 4) % len(WAVE_FRAMES))]
    wh = 650
    ww = int(round(wf.width * wh / wf.height))
    wf2 = wf.resize((ww, wh), Image.Resampling.LANCZOS)
    wa = smooth((lt - 0.25) / 0.55)
    float_y = math.sin(t * 1.9) * 8
    wx = 1330 + int((1 - ease_out(clamp((lt - 0.25) / 0.55))) * 50)
    wy = 258 + int(float_y)
    # 光晕
    g2 = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    ImageDraw.Draw(g2).ellipse([wx - 30, wy + 60, wx + ww + 30, wy + wh - 10], fill=(90, 170, 255, int(55 * wa)))
    g2 = g2.filter(ImageFilter.GaussianBlur(55))
    base = Image.alpha_composite(base, g2)
    wf2a = wf2.copy()
    wf2a.putalpha(wf2a.getchannel("A").point(lambda v: int(v * wa)))
    base.alpha_composite(wf2a, (wx, wy))
    return base


def compose_frame(paths: list[Path], fps: float, t: float) -> Image.Image:
    if t < OUTRO_START:
        base = real_frame(paths, fps, t).convert("RGBA")
    elif t < OUTRO_FULL:
        u = smooth((t - OUTRO_START) / XFADE)
        a = real_frame(paths, fps, t).convert("RGBA")
        b = outro_frame(t)
        # 交叉淡化
        base = Image.blend(a, b, u)
    else:
        base = outro_frame(t)

    # 全局淡入 / 淡出
    if t < 0.35:
        fade = smooth(t / 0.35)
        black = Image.new("RGBA", (W, H), (4, 7, 18, 255))
        base = Image.blend(black, base, fade)
    if t > DURATION - 0.45:
        k = smooth((DURATION - t) / 0.45)
        black = Image.new("RGBA", (W, H), (4, 7, 18, 255))
        base = Image.blend(black, base, k)

    # 底部字幕条
    cap = None
    for a, b, text in CAPTIONS:
        if a <= t < b:
            # 轻微淡入淡出，避免生硬切换
            cap_alpha = min(smooth((t - a) / 0.18), smooth((b - t) / 0.18))
            cap = text
            break
    else:
        cap_alpha = 0.0
    draw_bottom_bar(base, t, cap, cap_alpha)
    return base.convert("RGB")


# ---------------------------------------------------------------- 导出
def write_srt(path: Path) -> None:
    def ts(x: float) -> str:
        ms = int(round(x * 1000))
        h, ms = divmod(ms, 3600000)
        m, ms = divmod(ms, 60000)
        s, ms = divmod(ms, 1000)
        return f"{h:02d}:{m:02d}:{s:02d},{ms:03d}"

    rows = []
    for i, (a, b, text) in enumerate(CAPTIONS, 1):
        rows.append(f"{i}\n{ts(a)} --> {ts(b)}\n{text}\n")
    path.write_text("\n".join(rows), encoding="utf-8")


def write_timeline(path: Path) -> None:
    doc = {
        "video": "appdock_real_promo_1080p.mp4",
        "resolution": [W, H],
        "fps": FPS,
        "duration": DURATION,
        "source": "real/appdock_real_recording.mp4",
        "segments": [
            {"name": "before", "start": 0.0, "end": B_START_T, "source": [0.0, SRC_A_END]},
            {"name": "real_tidy", "start": B_FULL_T, "end": B_END_T, "source": [SRC_B_START, SRC_B_END]},
            {"name": "outro", "start": OUTRO_FULL, "end": DURATION},
        ],
        "captions": [{"start": a, "end": b, "text": text} for a, b, text in CAPTIONS],
    }
    path.write_text(json.dumps(doc, ensure_ascii=False, indent=2), encoding="utf-8")


def render(cover_only: bool = False) -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    cache_dir = Path(tempfile.gettempdir()) / "opencode_real_promo_frames"
    if cache_dir.exists():
        shutil.rmtree(cache_dir)
    print("extracting source frames...")
    paths, src_fps = extract_source_frames(cache_dir)
    print(f"source frames: {len(paths)} @ {src_fps:.2f}fps")

    if cover_only:
        # 选整理完成、小坞在画面中的时刻，无字幕条，带标题徽章
        t = 6.4
        base = real_frame(paths, src_fps, t).convert("RGBA")
        draw_bottom_bar(base, t, "小坞整理桌面 · 让桌面回到秩序", 1.0)
        base.convert("RGB").save(OUT / "cover_16x9.png")
        print("cover written")
        return

    audio = make_audio()
    write_srt(OUT / "subtitles.srt")
    write_timeline(OUT / "timeline.json")
    out = OUT / "appdock_real_promo_1080p.mp4"
    nframes = int(round(DURATION * FPS))
    cmd = [
        FFMPEG, "-hide_banner", "-loglevel", "error", "-y",
        "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{W}x{H}", "-r", str(FPS), "-i", "-",
        "-i", str(audio),
        "-c:v", "libx264", "-preset", "medium", "-crf", "18", "-pix_fmt", "yuv420p",
        "-c:a", "aac", "-b:a", "192k", "-ar", "48000", "-ac", "2",
        "-movflags", "+faststart", "-shortest", str(out),
    ]
    proc = subprocess.Popen(cmd, stdin=subprocess.PIPE)
    assert proc.stdin is not None
    for i in range(nframes):
        t = i / FPS
        frame = compose_frame(paths, src_fps, t)
        proc.stdin.write(np.asarray(frame, dtype=np.uint8).tobytes())
        if i % 60 == 0:
            print(f"frame {i}/{nframes} t={t:.2f}s")
    proc.stdin.close()
    code = proc.wait()
    if code != 0:
        raise RuntimeError(f"ffmpeg failed: {code}")
    print("video written:", out)


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "cover":
        render(cover_only=True)
    else:
        render()
