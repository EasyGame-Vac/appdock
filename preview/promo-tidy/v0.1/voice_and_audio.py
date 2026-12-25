"""一步生成：配音 → 时间轴 → 混音 → 字幕 / timeline.json。

用法（仓库根目录）：
    python preview/promo-tidy/v0.1/voice_and_audio.py
"""
from __future__ import annotations

import asyncio
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import build


def main():
    asyncio.run(build.synth_voice())
    build.build_timeline()
    build.synth_audio()
    build.write_srt(build.OUT / "subtitles.srt")
    build.write_timeline(build.OUT / "timeline.json")
    print("done.")


if __name__ == "__main__":
    main()
