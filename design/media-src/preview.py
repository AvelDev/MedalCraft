"""Podgląd: po 3 klatki z każdej sceny na jednym arkuszu. Użycie: python preview.py <plik.jpg>"""
import base64
import io
import pathlib
import sys
import time

from PIL import Image
from playwright.sync_api import sync_playwright

URL = (pathlib.Path(__file__).parent / "scenes.html").resolve().as_uri()
GPU = ["--use-angle=d3d11", "--enable-gpu", "--ignore-gpu-blocklist"]

with sync_playwright() as p:
    browser = p.chromium.launch(channel="chromium", args=GPU)
    page = browser.new_page()
    page.goto(URL)
    sheet = Image.new("RGB", (640 * 3, 360 * 6))
    for s in range(1, 7):
        try:
            page.evaluate(f"setup({s})")
        except Exception as e:
            print(str(e)[:900])
            continue
        t0 = time.time()
        for i, t in enumerate((1.2, 10.4, 20.3)):
            im = Image.open(io.BytesIO(base64.b64decode(page.evaluate(f"grab({t})"))))
            sheet.paste(im.resize((640, 360)), (640 * i, 360 * (s - 1)))
        print(s, round(time.time() - t0, 2), "s")
    sheet.save(sys.argv[1], quality=88)
    browser.close()
