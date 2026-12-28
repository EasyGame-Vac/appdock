"""AppDock 小坞整理桌面 · 29 秒 1080p 宣传短片（「未来桌面」叙事版）。

构建流程（在仓库根目录执行）：
    python preview/promo-tidy/v0.1/voice_and_audio.py   # edge-tts 配音 → 时间轴 → 混音 → 字幕/时间轴导出
    python preview/promo-tidy/v0.1/render_scenes.py all # 逐帧渲染 1080p + 叠加混音，输出最终 MP4
    python preview/promo-tidy/v0.1/extras.py            # 生成 16:9 与 B站 1146x717 封面

本文件提供：配音句表 / edge-tts 合成 / 时间轴 / 合成配乐与音效 / 混音 / 字幕导出。
"""
from __future__ import annotations

import argparse
import asyncio
import json
import math
import os
import subprocess
import sys
from functools import lru_cache
from pathlib import Path

import cv2
import imageio_ffmpeg
import numpy as np
from PIL import Image, ImageDraw, ImageFont, ImageFilter

OUT = Path(__file__).resolve().parent
ROOT = OUT.parents[2]
DIALOG = OUT / "dialog"
AUDIO = OUT / "audio"
P = DIALOG / "dialog.json"
W, H, FPS = 1920, 1080, 30
SR = 48000
FFMPEG = imageio_ffmpeg.get_ffmpeg_exe()

FONT_SC = "C:/Windows/Fonts/NotoSansSC-VF.ttf"
FONT_EN = "C:/Windows/Fonts/segoeuib.ttf"
FONT_LAT = "C:/Windows/Fonts/bahnschrift.ttf"
FONT_MONO = "C:/Windows/Fonts/consolab.ttf"

CYAN = (81, 228, 244)
LAV = (173, 147, 255)
PINK = (255, 160, 211)
WHITE = (244, 249, 255)
DIM = (148, 169, 203)
NAVY = (8, 14, 32)

# ---------------------------------------------------------------- 文案 / 逐句
# 首段从 0.0s 合成，其余段起点由上一段配音实际时长 + min_gap 推导。
# 2026-12-25 重写：完整链路（乱桌面 → 对话框说「以 XX 风格整理桌面」→ 确认 → 小坞整理），
# 实机段占主时长，旁白只描述用户视角的体验，不讲解动画制作过程。
LINES = [
    {"id": "hook", "text": "如果桌面，也能有自己的秩序？", "min_gap": 0.12},
    {"id": "vision", "text": "桌面不只是放下图标，而是每天都会更新的数字空间。", "min_gap": 0.10},
    {"id": "say", "text": "在小坞里说一句：以「工作 / 娱乐分区」风格整理桌面。", "min_gap": 0.10},
    {"id": "confirm", "text": "先看预览，确认之后，小坞一件一件把桌面摆好。", "min_gap": 0.10},
    {"id": "end", "text": "AppDock 开源免费，GitHub 搜索 EasyGame-Vac 斜杠 appdock，一起把桌面带向未来。", "min_gap": 0.1},
]
DURATION = 29.0
# 实机流程段（从 tidy 段开始）占 20s：与 real/tidy_scene_v12.mp4 时间线对齐；
# 片尾 22.3s 开始，给 end 配音（6.4s）留到 28.7s 收尾。
END_START = 22.3
# 字幕分段规则：按句读拆成 ≤16 字的屏幕行（保持配音一次生成，节奏自然）。
SPLIT = {
    "hook": ["如果桌面", "也能有自己的秩序？"],
    "vision": ["桌面不只是放下图标", "而是每天都会更新的数字空间"],
    "say": ["在小坞里说一句", "以「工作 / 娱乐分区」风格整理桌面"],
    "confirm": ["先看预览，确认之后", "小坞一件一件把桌面摆好"],
    "end": ["AppDock 开源免费", "GitHub 搜索 EasyGame-Vac/appdock", "一起把桌面，带向未来"],
}

# 整理动画节奏：与 crates/appdock-ui 的 TIDY_*_DUR 常量一致，默认速度 0.85×（prefs.layout_tidy_speed）。
TIDY_SPEED = 0.85
TIDY_D = dict(appear=0.24, run=0.30, grab=0.24, carry=0.30, place=0.24, cheer=0.28, leave=0.24)
TIDY_CARRY_CYCLES = 4  # MOVE_ORDER 长度


# ---------------------------------------------------------------- 工具
def ffmpeg(args: list[str], **kw):
    return subprocess.run([FFMPEG, "-hide_banner", "-loglevel", "error", "-y", *args], check=True, **kw)


def parse_aac_or_wav(path: Path) -> tuple[int, np.ndarray]:
    """读单声道 WAV 成 float32 数组。"""
    import wave

    with wave.open(str(path), "rb") as w:
        assert w.getsampwidth() == 2
        sr, ch, n = w.getframerate(), w.getnchannels(), w.getnframes()
        data = np.frombuffer(w.readframes(n), dtype="<i2").astype(np.float32) / 32768.0
    if ch > 1:
        data = data.reshape(-1, ch).mean(axis=1)
    return sr, data


def write_wav(path: Path, x: np.ndarray, sr: int = SR):
    import wave

    x = np.clip(x, -1, 1)
    pcm = (x * 32767.0).astype("<i2")
    with wave.open(str(path), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(sr)
        w.writeframes(pcm.tobytes())


def rgb(hex_: str) -> tuple[int, int, int]:
    hex_ = hex_.lstrip("#")
    return tuple(int(hex_[i : i + 2], 16) for i in (0, 2, 4))


# ---------------------------------------------------------------- 配音
# 每条配音一句文字，按标点拆成屏幕短句；句子起点由 edge-tts 的 WordBoundary 偏移算出。
VOICE_NAME = "zh-CN-XiaoyiNeural"
VOICE_RATE = "+18%"
BREAKS = "，。？！、"


async def synth_voice():
    import edge_tts

    DIALOG.mkdir(parents=True, exist_ok=True)

    async def one(line):
        mp3 = DIALOG / f"{line['id']}.mp3"
        wav = DIALOG / f"{line['id']}.wav"
        marks = DIALOG / f"{line['id']}.boundary.json"
        com = edge_tts.Communicate(line["text"], VOICE_NAME, rate=VOICE_RATE, pitch="+0Hz")
        marks_exist = marks.exists() and bool(json.loads(marks.read_text(encoding="utf-8")))
        if not mp3.exists() or not marks_exist or mp3.stat().st_size == 0:
            for attempt in range(4):
                com = edge_tts.Communicate(line["text"], VOICE_NAME, rate=VOICE_RATE, pitch="+0Hz")
                words = []
                with open(mp3, "wb") as f:
                    async for ch in com.stream():
                        if ch["type"] == "audio":
                            f.write(ch["data"])
                        elif ch["type"] in ("WordBoundary", "SentenceBoundary"):
                            words.append(
                                {"t": ch["offset"] / 1e7, "d": ch["duration"] / 1e7, "text": ch["text"]}
                            )
                if words:
                    break
            else:
                raise RuntimeError(f"edge-tts 未返回 {line['id']} 的时间边界")
            # 同一时间点只保留最细粒度
            seen, uniq = set(), []
            for w in words:
                if round(w["t"], 3) not in seen:
                    seen.add(round(w["t"], 3))
                    uniq.append(w)
            marks.write_text(json.dumps(uniq, ensure_ascii=False), encoding="utf-8")
        ffmpeg(["-i", str(mp3), "-ar", str(SR), "-ac", "1", "-c:a", "pcm_s16le", str(wav)])

    await asyncio.gather(*(one(l) for l in LINES))


def speech_window(line_id: str) -> tuple[float, float]:
    """返回该句真实发声区间（秒，相对音频文件开头）；去掉 edge-tts 头尾静音。"""
    sr, x = parse_aac_or_wav(DIALOG / f"{line_id}.wav")
    raw = len(x) / sr
    words = json.loads((DIALOG / f"{line_id}.boundary.json").read_text(encoding="utf-8"))
    if not words:
        idx = np.where(np.abs(x) > 0.015)[0]
        return (idx[0] / sr, idx[-1] / sr) if len(idx) else (0.0, raw)
    # WordBoundary offset 以 mp3 时间轴为准；mp3 解码后长度可能略长
    lead = max(0.0, words[0]["t"] - 0.05)
    last_end = min(raw, words[-1]["t"] + words[-1]["d"])
    return lead, last_end


def trim_voice_file(line: dict) -> dict:
    """把每句配音头部静音裁掉后重新写 wav；返回含真实起止的句子记录。"""
    sr, x = parse_aac_or_wav(DIALOG / f"{line['id']}.wav")
    lead, end = speech_window(line["id"])
    x = x[int(lead * sr) : min(len(x), int((end + 0.12) * sr))]
    write_wav(DIALOG / f"{line['id']}.trim.wav", x, sr)
    return {"lead": lead, "len": len(x) / sr, "orig_len": len(x) / sr + lead}


def build_timeline() -> dict:
    DIALOG.mkdir(parents=True, exist_ok=True)
    out = []
    cursor = 0.0
    for ln in LINES:
        sr, x = parse_aac_or_wav(DIALOG / f"{ln['id']}.wav")
        lead, tail = speech_window(ln["id"])
        dur = tail - lead + 0.12
        # 片尾配音对齐 END_START：把「end」这一句压到片尾画面上（否则会提前播完）。
        start = END_START + 0.15 if ln["id"] == "end" else max(cursor, 0.12)
        end = start + dur
        # 屏幕短句：按各短句的语音时长比例分配时间（长英文词按权重折算）
        parts = SPLIT.get(ln["id"], [ln["text"]])
        def weight(s: str) -> float:
            w = 0.0
            for ch_ in s:
                if ch_.isascii():
                    w += 0.10 if ch_ == " " else 0.15
                elif ch_ in BREAKS:
                    w += 0.03
                else:
                    w += 0.95
            return w
        ws = [weight(p) for p in parts]
        total_w = sum(ws)
        # 配音实际时长（说话区间）占 trim 后 dur 的比例 ≈ (dur-0.12)/dur
        speak = max(0.1, dur - 0.12)
        cursor_t = start
        chunks = []
        for k, p in enumerate(parts):
            if k == len(parts) - 1:
                b = end
            else:
                # 给句读一点换气：非末句稍短，末句稍长
                pad = 0.0
                shares = ws[: len(parts)]
                # 动态：已分配时间
                ratio = ws[k] / sum(ws[k:])
                span = end - cursor_t
                b = cursor_t + (span - 0.12 * (len(parts) - 1 - k) / len(parts)) * ratio
            chunks.append({"text": p, "start": round(cursor_t, 3), "end": round(b, 3)})
            cursor_t = b
        chunks[0]["start"] = round(start, 3)
        chunks[-1]["end"] = round(end, 3)
        out.append(
            {
                **ln,
                "start": round(start, 3),
                "end": round(end, 3),
                "dur": round(dur, 3),
                "trim_lead": round(lead, 3),
                "chunks": chunks,
                "say_end": round(start + dur * 0.985, 3),
            }
        )
        cursor = end + ln["min_gap"] - 0.06  # 已含 0.12 尾巴
    # 片头钩子与片尾分别适配（记录最终使用的分段文本）
    data = {
        "duration": DURATION,
        "fps": FPS,
        "size": [W, H],
        "voice": VOICE_NAME,
        "voice_rate": VOICE_RATE,
        "lines": out,
        "ending_start": END_START,
    }
    last_say = data["lines"][-1]["say_end"]
    if last_say > DURATION - 0.1:
        raise RuntimeError(f"配音排到 {last_say}s，片尾只剩 {DURATION - last_say:.2f}s（至少 0.1s）")
    if last_say > END_START and data["lines"][-1]["id"] != "end":
        data["ending_start"] = round(last_say + 0.05, 3)
        END_START_SETTING[0] = data["ending_start"]
    P.write_text(json.dumps(data, ensure_ascii=False, indent=2), encoding="utf-8")
    return data


END_START_SETTING = [END_START]


def end_start() -> float:
    return END_START_SETTING[0]


# ---------------------------------------------------------------- 音频合成
def midi(m: float) -> float:
    return 440.0 * 2 ** ((m - 69) / 12)


def add(buf: np.ndarray, start: float, sig: np.ndarray, gain: float = 1.0):
    i = int(round(start * SR))
    if i >= len(buf):
        return
    j = min(len(buf), i + len(sig))
    buf[i:j] += sig[: j - i] * gain


def synth_bed(total: float, lines: list[dict], bed_only: bool = False):
    """96 BPM 未来感氛围配乐：宽广 pad + 轻 house 节拍，全合成无版权素材。"""
    from scipy.signal import butter, sosfilt

    bpm = 96.0
    beat = 60.0 / bpm
    bar = beat * 4
    n = int(round(total * SR))
    t = np.arange(n, dtype=np.float64) / SR
    music = np.zeros(n, dtype=np.float64)
    drums = np.zeros(n, dtype=np.float64)

    # 和弦进行：Cmaj9 - Am9 - Fmaj7 - G6/9（4 小节循环）
    chords = [
        [60, 64, 67, 71, 74],  # Cmaj9
        [57, 60, 64, 67, 71],  # Am9
        [53, 57, 60, 64, 67],  # Fmaj9
        [55, 59, 62, 67, 71],  # G6/9
    ]
    # 片段结构：0-3 bar 引子，3-10 主歌，10-15 副歌，15+ 收束
    def sec(bar_idx: int) -> str:
        if bar_idx < 3:
            return "intro"
        if bar_idx < 10:
            return "verse"
        if bar_idx < 15:
            return "chorus"
        return "outro"

    rnd = np.random.default_rng(0x5A17)

    def pluck(freq: float, dur: float, kind: str = "pad") -> np.ndarray:
        tt = np.arange(int(dur * SR)) / SR
        if kind == "pad":
            env = np.minimum(1.0, tt / 0.6) * np.exp(-tt / (dur * 0.85))
            sig = (
                np.sin(2 * np.pi * freq * tt + 0.18 * np.sin(2 * np.pi * 0.21 * tt))
                + 0.32 * np.sin(2 * np.pi * freq * 2.002 * tt + 0.25 * np.sin(2 * np.pi * 0.13 * tt))
                + 0.14 * np.sin(2 * np.pi * freq * 3.001 * tt)
                + 0.05 * np.sin(2 * np.pi * freq * 4.0 * tt)
            ) * env
            return sig * 0.19
        # arp / bell
        env = np.exp(-tt * (5.5 if kind == "bell" else 8.5)) * np.minimum(1.0, tt / 0.004)
        sig = (
            np.sin(2 * np.pi * freq * tt)
            + 0.34 * np.sin(2 * np.pi * freq * 2 * tt)
            + (0.10 if kind == "bell" else 0.02) * np.sin(2 * np.pi * freq * 3 * tt)
        ) * env
        return sig * (0.17 if kind == "bell" else 0.13)

    def kick() -> np.ndarray:
        tt = np.arange(int(0.32 * SR)) / SR
        f = 44 + 105 * np.exp(-tt * 28)
        ph = 2 * np.pi * np.cumsum(f) / SR
        return np.sin(ph) * np.exp(-tt * 11.5) * 0.55 + np.exp(-tt * 140) * rnd.standard_normal(len(tt)) * 0.14

    def clap() -> np.ndarray:
        tt = np.arange(int(0.18 * SR)) / SR
        noise = rnd.standard_normal(len(tt))
        env = (np.exp(-tt * 28) + 0.6 * np.exp(-((tt - 0.012) ** 2) / 0.00005)) * 0.0
        env = np.exp(-tt * 26)
        sos = butter(2, [950, 3200], btype="bandpass", fs=SR, output="sos")
        return sosfilt(sos, noise * env) * 0.28

    def hat(length: float = 0.045, g: float = 1.0) -> np.ndarray:
        tt = np.arange(int(length * SR)) / SR
        sos = butter(2, 7200, btype="highpass", fs=SR, output="sos")
        return sosfilt(sos, rnd.standard_normal(len(tt)) * np.exp(-tt * 90)) * 0.09 * g

    def bass(freq: float, dur: float) -> np.ndarray:
        tt = np.arange(int(dur * SR)) / SR
        env = np.minimum(1, tt / 0.01) * np.exp(-tt * 2.6)
        sig = np.sin(2 * np.pi * freq * tt) + 0.30 * np.sin(4 * np.pi * freq * tt)
        return np.tanh(sig * 1.7) * env * 0.27

    n_bars = int(math.ceil(total / bar))
    for b in range(n_bars):
        b0 = b * bar
        s = sec(b)
        ch = chords[b % 4]
        for m in ch:
            add(music, b0, pluck(midi(m), bar * 1.05, "pad"), 0.55 if s != "outro" else 0.7)
        # 琶音
        arp_pat = [0, 2, 1, 3, 2, 1, 3, 2]
        step = beat / 2
        if s in ("verse", "chorus", "outro"):
            for k in range(8):
                if s == "outro" and k > 4:
                    break
                m = ch[arp_pat[k]] + 12 + (12 if (s == "chorus" and k % 4 == 3) else 0)
                add(music, b0 + k * step, pluck(midi(m), 0.55, "bell" if s == "chorus" else "pluck"), 0.55)
        if s == "verse" and b % 2 == 1:
            for k in range(4):
                add(music, b0 + (k + 0.5) * beat, pluck(midi(ch[2] + 24), 0.55, "bell"), 0.22)
        # 贝斯与鼓
        if s in ("verse", "chorus", "outro"):
            root = ch[0] - 12
            pat = [0, 0.5, 0.75, 1.0, 1.5, 2.0, 2.5, 2.75, 3.0, 3.5]
            g = 1 if s == "verse" else 1.10
            for p in pat:
                note = root + (12 if (s == "chorus" and p in (1.5, 3.5)) else 0)
                add(music, b0 + p * beat, bass(midi(note), step * 0.82), 0.63 * g)
            if s != "outro":
                for p in (0, 1, 2, 3):
                    add(drums, b0 + p * beat, kick(), 0.9 if s == "verse" else 1.0)
                for p in (1, 3):
                    add(drums, b0 + p * beat, clap(), 0.85)
                for k in range(8):
                    add(drums, b0 + k * step, hat(0.045, 0.8 if k % 2 else 1.0), 0.65)
                if s == "chorus":
                    for k in range(4):
                        add(drums, b0 + (k + 0.75) * beat, hat(0.03, 0.65), 0.42)
            else:
                for p in (0, 2):
                    add(drums, b0 + p * beat, kick(), 0.6)
        else:
            for p in (0, 2):
                add(drums, b0 + p * beat, kick(), 0.48 if s == "intro" else 0.5)
            for k in range(4):
                add(music, b0 + k * beat, hat(0.04, 0.8), 0.5)

    # 副歌轻量主旋律（不压人声，高八度钟琴感）
    lead = [
        (0, 76, 0.5), (0.5, 79, 0.5), (1, 83, 0.75), (1.75, 81, 0.25), (2, 79, 0.5), (2.5, 76, 0.5), (3, 74, 0.5), (3.5, 76, 0.5),
        (4, 74, 0.5), (4.5, 76, 0.5), (5, 79, 0.75), (5.75, 76, 0.25), (6, 74, 0.5), (6.5, 71, 0.5), (7, 74, 0.5), (7.5, 76, 0.5),
        (8, 72, 0.5), (8.5, 76, 0.5), (9, 79, 0.75), (9.75, 76, 0.25), (10, 74, 0.5), (10.5, 72, 0.5), (11, 69, 0.5), (11.5, 72, 0.5),
        (12, 72, 0.5), (12.5, 74, 0.5), (13, 76, 0.75), (13.75, 79, 0.25), (14, 81, 0.5), (14.5, 79, 0.5), (15, 76, 0.75), (15.75, 74, 0.25),
    ]
    chorus0 = 10 * bar
    for off, m, bt in lead[:20]:
        add(music, chorus0 + off * beat, pluck(midi(m), bt * beat * 1.2, "bell"), 0.5)
    # 结尾长音：C add9
    outro0 = 15 * bar
    for k, m in enumerate([60, 67, 72, 76, 74]):
        add(music, outro0, pluck(midi(m), 4.2, "pad"), 0.95 - 0.08 * k)
    add(music, outro0 + 0.02, pluck(midi(88), 4.0, "bell"), 0.45)

    # 侧链：底鼓处把音乐压低
    side = np.ones(n)
    for b in range(n_bars):
        s = sec(b)
        if s not in ("verse", "chorus", "outro"):
            continue
        dur_s = 0.17
        k = int(dur_s * SR)
        shape = 1 - 0.38 * np.exp(-np.arange(k) / SR * 17)[::-1].cumsum()[::-1] / (k / 3.2)
        idx = int(b * bar * SR)
        for p in (0, 1, 2, 3) if s != "outro" else (0, 2):
            i = idx + int(p * beat * SR)
            j = min(n, i + k)
            if j - i == k:
                side[i:j] = np.minimum(side[i:j], 1 - 0.42 * np.exp(-np.arange(k) / SR * 16))
    mix = music * side * 0.82 + drums * 0.70
    # 轻微立体 widening 省略，改为和声均衡 + 混响感
    sos_hp = butter(2, 70, btype="highpass", fs=SR, output="sos")
    mix = sosfilt(sos_hp, mix)
    # 整体淡入淡出
    fade_in = np.minimum(1, t / 0.35)
    fade_out = np.clip((total - t) / 0.9, 0, 1)
    mix *= fade_in * fade_out
    return mix.astype(np.float32)


def sfx_bed(lines: list[dict], total: float, beat: float = 60 / 112):
    n = int(round(total * SR))
    sfx = np.zeros(n, dtype=np.float64)
    rnd = np.random.default_rng(11)

    def tick(f: float = 2100.0, tone: float = 4300.0, decay: float = 58.0, dur: float = 0.075, gain: float = 0.11):
        tt = np.arange(int(dur * SR)) / SR
        return (
            np.sin(2 * np.pi * f * tt) * np.exp(-tt * decay) * 0.6
            + np.sin(2 * np.pi * tone * tt) * np.exp(-tt * decay * 1.7) * 0.32
            + np.exp(-tt * 150) * rnd.standard_normal(len(tt)) * 0.15
        ) * gain

    def pop(g: float = 1.0, f0: float = 320.0, f1: float = 640.0, dur: float = 0.09):
        tt = np.arange(int(dur * SR)) / SR
        f = f0 + (f1 - f0) * (1 - np.exp(-tt * 32))
        ph = 2 * np.pi * np.cumsum(f) / SR
        return np.sin(ph) * np.exp(-tt * 36) * g * 0.2

    def whoosh(dur: float = 0.22, f_lo: float = 700.0, f_hi: float = 3600.0, g: float = 1.0):
        tt = np.arange(int(dur * SR)) / SR
        nz = rnd.standard_normal(len(tt))
        # 时间变化低通，近似上扬 / 下滑气流
        k = int(dur * SR)
        out = np.zeros(k)
        state = 0.0
        for i in range(k):
            alpha = f_lo / SR + (f_hi - f_lo) / SR * (0.5 + 0.5 * np.sin(np.pi * i / k))
            state += alpha * (nz[i] - state)
            out[i] = state
        return out * np.sin(np.pi * np.clip(tt / dur, 0, 1)) ** 1.4 * g * 0.45

    def sparkle(base: float = 88.0, g: float = 0.12):
        notes = [12, 16, 19, 24, 28]
        length = 0.9
        tt = np.arange(int(length * SR)) / SR
        sig = np.zeros(len(tt))
        for k, m in enumerate(notes):
            d = int(k * 0.055 * SR)
            seg = tt[: len(tt) - d]
            f = midi(base + m)
            env = np.exp(-seg * 7.5)
            sig[d:] += (np.sin(2 * np.pi * f * seg) + 0.3 * np.sin(2 * np.pi * f * 2 * seg)) * env
        return sig * g

    # 整理动画时间轴（与画面 tidy_timeline 保持同步；只保留轻量拟音，避免盖过旁白）
    for tm, kind in tidy_event_times():
        if kind == "carry":
            add(sfx, tm, whoosh(0.30, 500, 3000, 0.55))
        elif kind == "place":
            add(sfx, tm, tick(720, 1900, 58) * 0.7)
            add(sfx, tm, pop(0.4, 300, 480, 0.1), 0.55)
        elif kind == "cheer":
            add(sfx, tm, sparkle(79, 0.12), 0.45)
        elif kind == "leave":
            add(sfx, tm, tick(980, 1500, 50), 0.42)
        elif kind == "appear":
            add(sfx, tm, sparkle(82, 0.10), 0.42)
    # 开场有序归位：一段轻盈上升 sparkle
    add(sfx, 2.06, sparkle(84, 0.13), 0.55)
    # 片尾 Star 点击
    es = lines_end_start(lines)
    add(sfx, es + 2.75, tick(1400, 3100, 45), 0.7)
    add(sfx, es + 2.9, sparkle(76, 0.14), 0.35)
    # 段落转场 whoosh（对应字幕切换）
    for ln in lines[1:]:
        add(sfx, ln["start"] - 0.20, whoosh(0.22, 320, 2400, 0.45), 0.35)
    return sfx.astype(np.float32)


def lines_end_start(lines: list[dict] | None = None) -> float:
    if lines is None:
        lines = json.loads(P.read_text(encoding="utf-8"))["lines"]
    return min(END_START, max(lines[-1]["say_end"] + 0.05, END_START))


def tidy_timeline(start: float) -> list[tuple[float, str, dict]]:
    """小坞整理动画事件时间轴：与 tidy.rs/lib.rs 一致，所有时长按 speed 缩放（time_scale）。"""
    d = {k: v / TIDY_SPEED for k, v in TIDY_D.items()}
    ev = []
    t = start
    ev.append((t, "appear", {}))
    t += d["appear"]
    for i in range(TIDY_CARRY_CYCLES):
        ev.append((t, "run", {"i": i}))
        t += d["run"]
        ev.append((t, "grab", {"i": i}))
        t += d["grab"]
        ev.append((t, "carry", {"i": i}))
        t += d["carry"]
        ev.append((t, "place", {"i": i}))
        t += d["place"]
    ev.append((t, "cheer", {}))
    t += d["cheer"]
    ev.append((t, "leave", {}))
    t += d["leave"]
    return ev


def tidy_event_times() -> list[tuple[float, str]]:
    """整理动画的拟音时间点：录屏（real/tidy_scene_v12.mp4）中 6.93s 点击「应用排序」后
    开始真实整理动画（0.85×，从 appear 到 leave 共 ~6.9s）。画面 tidy 段起点 = 7.65s
    （实机录屏从 0.1s 处开始播放，即 7.65s 处对应录屏 0.1s）。"""
    lines = json.loads(P.read_text(encoding="utf-8"))["lines"]
    tidy_start = 7.65  # 与 render_scenes.tidy_begin() 一致
    # 录屏 6.93s 应用 → 动画 6.93s 开始；换算到成片时间并叠加 0.1s 偏移（录屏 0.1s = 成片 tidy_start）
    record_apply = 6.93
    base = tidy_start + (record_apply - 0.1)
    return [(base + (t - 0.0), kind) for t, kind, _ in tidy_timeline(0.0)]


# ---------------------------------------------------------------- 混音
def synth_audio():
    from scipy.signal import butter, sosfilt

    AUDIO.mkdir(parents=True, exist_ok=True)
    data = json.loads(P.read_text(encoding="utf-8"))
    total = float(data["duration"])
    n = int(round(total * SR))
    t = np.arange(n, dtype=np.float64) / SR

    # 人声轨：逐句裁剪头静音后按时间轴放置
    vocal = np.zeros(n, dtype=np.float64)
    for ln in data["lines"]:
        sr, x = parse_aac_or_wav(DIALOG / f"{ln['id']}.wav")
        lead = float(ln["trim_lead"])
        seg = x[int(lead * sr) : min(len(x), int((lead + ln["dur"]) * sr))]
        seg = seg.astype(np.float64)
        # 轻柔 3ms 淡入淡出，避免爆音
        f = min(int(0.004 * SR), len(seg) // 4)
        if f > 0:
            seg[:f] *= np.linspace(0, 1, f)
            seg[-f:] *= np.linspace(1, 0, f)
        i = int(round(ln["start"] * SR))
        j = min(n, i + len(seg))
        vocal[i:j] += seg[: j - i]
    # 人声压缩（轻）+ 去低频
    sos_vp = butter(2, 90, btype="highpass", fs=SR, output="sos")
    vocal = sosfilt(sos_vp, vocal)
    vocal = np.tanh(vocal * 1.25) / 1.25

    music = synth_bed(total, data["lines"]).astype(np.float64)
    sfx = sfx_bed(data["lines"], total).astype(np.float64)

    # 人声出现时，BGM 通过侧链平滑下避让
    env = np.abs(vocal)
    sos_env = butter(2, 5.0, btype="lowpass", fs=SR, output="sos")
    env = np.clip(sosfilt(sos_env, env), 0, 1)
    env = np.clip(env * 12.0, 0, 1)
    env = np.clip(sosfilt(sos_env, env), 0, 1)
    duck = 1.0 - 0.42 * env
    rms = lambda a: float(np.sqrt(np.mean(a**2)))  # noqa: E731
    print("rms vocal/music/sfx:", round(rms(vocal), 4), round(rms(music), 4), round(rms(sfx), 4))
    # 目标响度比例：人声 -14 LUFS 附近，音乐 -26，音效 -30
    mix = vocal * 0.92 + music * duck * 0.30 + sfx * 0.36
    mix = np.tanh(mix * 1.05)
    # 响度归一到约 -16 LUFS（社交/视频平台常规目标），峰值限幅
    target_rms = 0.112
    cur_rms = float(np.sqrt(np.mean(mix**2)))
    gain = target_rms / max(1e-6, cur_rms)
    mix *= gain
    peak = float(np.max(np.abs(mix)))
    if peak > 0.89:
        mix = np.tanh(mix * 1.02) * (0.89 / np.tanh(1.02))
    # 结尾淡出（最后一句结束之后、片尾镜头末尾收束）
    last_say = float(data["lines"][-1]["say_end"])
    outro = np.clip((t - last_say) / 0.8, 0, 1)
    fade = np.clip((total - t) / 0.9, 0, 1) * (1.0 - 0.85 * outro)
    mix *= fade
    # 立体声输出：中置人声，左右声道微延迟（ Haas 轻微宽度，不引入相位问题）
    delay_s = int(0.006 * SR)
    left = mix
    right = np.concatenate([np.zeros(delay_s), mix[:-delay_s]])
    side = (left - right) * 0.12
    left = left + side
    right = right - side
    stereo = np.stack([left, right], axis=1).astype(np.float32)
    stereo = np.clip(stereo, -1, 1)
    import wave

    pcm = (stereo * 32767.0).astype("<i2")
    with wave.open(str(AUDIO / "mix.wav"), "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(SR)
        w.writeframes(pcm.tobytes())

    # 同时导出人声轨与配乐轨，便于后续调整
    write_wav(AUDIO / "vocal_only.wav", vocal.astype(np.float32), SR)
    write_wav(AUDIO / "music_only.wav", (music * duck * 0.30).astype(np.float32), SR)
    print("audio mix written:", AUDIO / "mix.wav", f"{len(mix) / SR:.2f}s")


def write_srt(path: Path):
    data = json.loads(P.read_text(encoding="utf-8"))
    def ts(x):
        ms = int(round(x * 1000))
        h, ms = divmod(ms, 3600000)
        m, ms = divmod(ms, 60000)
        s, ms = divmod(ms, 1000)
        return f"{h:02d}:{m:02d}:{s:02d},{ms:03d}"
    idx = 1
    rows = []
    for ln in data["lines"]:
        for ch in ln["chunks"]:
            rows.append(f"{idx}\n{ts(ch['start'])} --> {ts(ch['end'])}\n{ch['text']}\n")
            idx += 1
    path.write_text("\n".join(rows), encoding="utf-8")
    print("srt written:", path, idx - 1, "cues")


def write_timeline(path: Path):
    import render_scenes as rs

    data = json.loads(P.read_text(encoding="utf-8"))
    segs = [{"name": n, "start": round(a, 3), "end": round(b, 3)} for n, a, b, _ in rs.SEGMENTS]
    doc = {
        "video": "appdock_tidy_promo_1080p.mp4",
        "resolution": f"{W}x{H}",
        "fps": FPS,
        "duration": data["duration"],
        "voice": data["voice"],
        "voice_rate": data["voice_rate"],
        "segments": segs,
        "captions": [
            {"start": c["start"], "end": c["end"], "text": c["text"]}
            for ln in data["lines"]
            for c in ln["chunks"]
        ],
    }
    path.write_text(json.dumps(doc, ensure_ascii=False, indent=2), encoding="utf-8")
    print("timeline written:", path)
