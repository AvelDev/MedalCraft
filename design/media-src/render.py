"""Renders the demo clips to ../prototype/media.

Picture: shaders from scenes.html. Sound: synthesis in numpy, the game and the microphone separately.
Usage: python render.py [scene numbers]. Requires: playwright (chromium), numpy, pillow, ffmpeg in PATH.
"""
import base64
import io
import json
import pathlib
import subprocess
import sys
import wave

import numpy as np
from PIL import Image, ImageEnhance
from playwright.sync_api import sync_playwright

HERE = pathlib.Path(__file__).parent
OUT = HERE.parent / "prototype" / "media"
FPS, DUR, SR = 30, 24, 48000
N = SR * DUR
TT = np.arange(N) / SR
GPU = ["--use-angle=d3d11", "--enable-gpu", "--ignore-gpu-blocklist"]


def ff(*args, **kw):
    subprocess.run(["ffmpeg", "-y", "-loglevel", "error", *map(str, args)], check=True, **kw)


def lp(x, k):
    """Fast low-pass filter (moving average)."""
    c = np.cumsum(np.pad(x, (k, 0)))
    return (c[k:] - c[:-k]) / k


def burst(sig, t0, length, tau, amp, k=1, rng=None):
    a = int(t0 * SR)
    n = min(int(length * SR), N - a)
    if a < 0 or n <= 0:
        return
    e = np.exp(-np.arange(n) / SR / tau)
    sig[a:a + n] += lp(rng.standard_normal(n), k) * np.sqrt(k) * e * amp


def tone(sig, t0, length, f0, f1, amp, tau=0.2):
    a = int(t0 * SR)
    n = min(int(length * SR), N - a)
    if n <= 0:
        return
    f = np.linspace(f0, f1, n)
    sig[a:a + n] += np.sin(2 * np.pi * np.cumsum(f) / SR) * np.exp(-np.arange(n) / SR / tau) * amp


def game_audio(s):
    r = np.random.default_rng(s)
    noise = r.standard_normal(N)
    out = lp(noise, 160) * 1.1
    if s == 1:
        for k in range(12):
            for j in range(3):
                burst(out, k * 2.14 + j * 0.15, 0.4, 0.05, 0.55, 5, r)
                tone(out, k * 2.14 + j * 0.15, 0.2, 140, 45, 0.4, 0.05)
        for k in range(48):
            burst(out, k * 0.49, 0.1, 0.02, 0.12, 40, r)
    elif s == 2:
        f = 88 + 26 * np.abs(np.sin(TT * 1.3)) + 6 * np.sin(TT * 0.7)
        ph = 2 * np.pi * np.cumsum(f) / SR
        out += 0.2 * (np.sin(ph) + 0.6 * np.sin(2 * ph) + 0.4 * np.sin(3.01 * ph) + 0.25 * np.sin(5 * ph))
        out += lp(noise, 14) * 0.35
    elif s == 3:
        out += 0.16 * np.sin(2 * np.pi * 55 * TT) + 0.1 * np.sin(2 * np.pi * 82.6 * TT + 2 * np.sin(TT))
        out += lp(noise, 50) * 0.8
        t = 0.0
        while t < DUR:
            if t % 4 < 2.2:
                tone(out, t, 0.25, 1700, 260, 0.2, 0.07)
            t += 0.247
        for k in range(1, 6):
            burst(out, k * 4, 1.4, 0.35, 0.6, 60, r)
    elif s == 4:
        for i, k in enumerate(np.arange(0.2, DUR, 0.36)):
            burst(out, k, 0.12, 0.03, 0.2, 18, r)
            if (k % 6) < 2.6:
                burst(out, k + 0.1, 0.15, 0.03, 0.45, 8, r)
        scale = [220, 277.2, 329.6, 440, 415.3, 329.6]
        for i, k in enumerate(np.arange(0, DUR, 1.0)):
            tone(out, k, 1.6, scale[i % 6], scale[i % 6], 0.09, 0.6)
    elif s == 5:
        sw = 0.35 + 0.65 * np.abs(np.cos(TT * 1.5))
        out += lp(noise, 6) * 0.42 * sw + lp(noise, 90) * 1.4
        for k in range(24):
            if np.sin(k * 0.9 - 0.6) > 0.95:
                burst(out, k + 0.7, 0.5, 0.12, 0.6, 50, r)
    else:
        k = 0.0
        while k < DUR:
            tone(out, k, 1.0, 320, 900, 0.18, 0.45)
            burst(out, k + 1.1, 1.0, 0.25, 0.6, 30, r)
            tone(out, k + 1.1, 0.8, 180, 50, 0.4, 0.25)
            k += 3.4
        for k in np.arange(0.3, DUR, 0.41):
            burst(out, k, 0.1, 0.02, 0.14, 7, r)
    return np.tanh(out * 1.1) * 0.7


def mic_audio(s):
    """Murmur with the rhythm of speech: syllables with formants, in several utterances."""
    r = np.random.default_rng(100 + s)
    out = lp(r.standard_normal(N), 30) * 0.03
    t = r.uniform(0.6, 2)
    while t < DUR - 1:
        for _ in range(r.integers(4, 11)):
            d = r.uniform(0.09, 0.22)
            a, n = int(t * SR), int(d * SR)
            if a + n >= N:
                break
            f0 = r.uniform(105, 150)
            f1, f2 = r.uniform(350, 750), r.uniform(1000, 1900)
            ph = 2 * np.pi * np.cumsum(np.linspace(f0 * 1.06, f0 * 0.95, n)) / SR
            v = np.zeros(n)
            for h in range(1, 18):
                f = h * f0
                v += np.sin(h * ph) * (np.exp(-((f - f1) / 160) ** 2) + 0.5 * np.exp(-((f - f2) / 220) ** 2) + 0.05)
            out[a:a + n] += v * np.hanning(n) * r.uniform(0.18, 0.4)
            t += d + r.uniform(0.01, 0.07)
        t += r.uniform(1.2, 3.6)
    return np.tanh(out) * 0.8


def write_wav(path, x):
    with wave.open(str(path), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(SR)
        w.writeframes((np.clip(x, -1, 1) * 32000).astype("<i2").tobytes())


def peaks(x, per_sec=20):
    b = np.abs(x).reshape(DUR * per_sec, -1).max(axis=1)
    return [int(v) for v in np.clip(b * 100, 2, 99)]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    all_peaks = {s: {"game": peaks(game_audio(s)), "mic": peaks(mic_audio(s))} for s in range(1, 7)}
    scenes = [int(a) for a in sys.argv[1:]] or range(1, 7)
    with sync_playwright() as p:
        browser = p.chromium.launch(channel="chromium", args=GPU)
        page = browser.new_page()
        page.goto((HERE / "scenes.html").resolve().as_uri())
        for s in scenes:
            page.evaluate(f"setup({s})")
            g, m = game_audio(s), mic_audio(s)
            gw, mw = OUT / f"g{s}.wav", OUT / f"m{s}.wav"
            write_wav(gw, g)
            write_wav(mw, m)
            ff("-i", gw, "-c:a", "aac", "-b:a", "64k", OUT / f"game-{s}.m4a")
            ff("-i", mw, "-c:a", "aac", "-b:a", "48k", OUT / f"mic-{s}.m4a")
            enc = subprocess.Popen(
                ["ffmpeg", "-y", "-loglevel", "error", "-f", "image2pipe", "-framerate", str(FPS), "-c:v", "mjpeg",
                 "-i", "-", "-i", str(gw), "-i", str(mw), "-filter_complex", "[1:a][2:a]amix=2:normalize=0[a]",
                 "-map", "0:v", "-map", "[a]", "-c:v", "libx264", "-preset", "slow", "-crf", "31", "-g", "30",
                 "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "80k", "-movflags", "+faststart", "-t", str(DUR),
                 str(OUT / f"scene-{s}.mp4")], stdin=subprocess.PIPE)
            strip = Image.new("RGB", (160 * DUR, 90))
            for i in range(FPS * DUR):
                jpg = base64.b64decode(page.evaluate(f"grab({i / FPS})"))
                enc.stdin.write(jpg)
                if i % FPS == 0:
                    im = Image.open(io.BytesIO(jpg)).convert("RGB")
                    sec = i // FPS
                    strip.paste(im.resize((160, 90), Image.LANCZOS), (160 * sec, 0))
                    if sec % 2 == 0:
                        im.resize((640, 360), Image.LANCZOS).save(OUT / f"thumb-{s}-{sec:02d}.jpg", quality=80)
            enc.stdin.close()
            enc.wait()
            strip.save(OUT / f"strip-{s}.jpg", quality=72)
            gw.unlink()
            mw.unlink()
            print("scene", s, "ready", flush=True)

        def crop(s, t, x, y, size, out, sat=1.0):
            page.evaluate(f"setup({s})")
            im = Image.open(io.BytesIO(base64.b64decode(page.evaluate(f"grab({t})")))).convert("RGB")
            im = im.crop((x, y, x + size, y + size)).resize((160, 160), Image.LANCZOS)
            ImageEnhance.Color(im).enhance(sat).save(OUT / out, quality=86)

        # Avatars: frames from the games, as real players have
        for i, a in enumerate([(5, 20.3, 690, 200, 150), (2, 1.2, 420, 270, 190), (6, 10.4, 380, 270, 120),
                               (3, 20.3, 690, 190, 200), (4, 10.4, 540, 150, 260), (5, 1.2, 600, 60, 210),
                               (1, 1.2, 310, 210, 130), (2, 20.3, 760, 60, 200), (6, 1.2, 560, 160, 110),
                               (4, 20.3, 120, 60, 230)]):
            crop(*a, f"av-{i}.jpg", 1.1)
        browser.close()
    (OUT.parent / "js" / "peaks.js").write_text(
        "// Generated by design/media-src/render.py: volume peaks, 20 per second\nwindow.PEAKS = "
        + json.dumps(all_peaks, separators=(",", ":")) + ";\n", encoding="utf-8")


if __name__ == "__main__":
    main()
