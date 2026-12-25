"""重录实机素材（console-tidy 场景）→ preview/promo-tidy/v0.1/real/tidy_scene_v6.mp4

运行前提：
- 开发版已构建（cargo build -p appdock-desktop）
- 隔离的 APPDATA / LOCALAPPDATA（本目录 env/），不触碰用户真实数据目录
- 网络不需要；不操作窗口、不注入键鼠；全部在 Rune 无头渲染里完成

用法（仓库根目录）：
    python preview/promo-tidy/v0.1/real/record_real.py
"""
from __future__ import annotations

import os
import shutil
import subprocess
import sys
from pathlib import Path

REAL = Path(__file__).resolve().parent
ROOT = REAL.parents[3]
EXE = ROOT / "target" / "debug" / "appdock-desktop.exe"
OUT = REAL / "tidy_scene_v6.mp4"
ENV = REAL / "env"


def ffmpeg_dir() -> str:
    import imageio_ffmpeg

    exe = Path(imageio_ffmpeg.get_ffmpeg_exe())
    alias = exe.parent / "ffmpeg.exe"
    if not alias.exists():
        shutil.copyfile(exe, alias)
    return str(exe.parent)


def main():
    if not EXE.exists():
        sys.exit(f"缺少开发版：{EXE}")
    app = ENV / "AppDataDev"
    local = ENV / "LocalAppDataDev"
    app.mkdir(parents=True, exist_ok=True)
    local.mkdir(parents=True, exist_ok=True)
    env = os.environ.copy()
    env.update(
        {
            "APPDOCK_CHANNEL": "dev",
            "APPDATA": str(app),
            "LOCALAPPDATA": str(local),
            "RUNE_PERF_WARN": "0",
            "PATH": ffmpeg_dir() + os.pathsep + env.get("PATH", ""),
        }
    )
    cmd = [
        str(EXE),
        "--scene", "console-tidy",
        "--size", "1920x1080",
        "--scale", "1",
        "--fps", "60",
        "--duration", "8",
        "--video", str(OUT),
    ]
    print("run:", " ".join(cmd))
    r = subprocess.run(cmd, env=env)
    if r.returncode != 0 or not OUT.exists():
        sys.exit(f"录制失败（exit {r.returncode}）")
    print("ok:", OUT, OUT.stat().st_size, "bytes")


if __name__ == "__main__":
    main()
