"""Makes the Windows icon from the logo. Usage: make.py <logo.svg> <medalcraft.ico>
Needs Pillow. Every size is drawn on its own, so none is a blurred copy of another."""
import io
import re
import struct
import sys

from PIL import Image, ImageDraw

SIZES = (16, 20, 24, 32, 40, 48, 64, 256)
FINE = 16  # subpixels per pixel


def attributes(svg, tag):
    return dict(re.findall(r'([\w-]+)="([^"]*)"', re.search(rf"<{tag} ([^>]*)/>", svg)[1]))


def points(path):
    """Only what the logo uses: M, l, v, V, L with absolute or relative numbers."""
    at, out = (0.0, 0.0), []
    for command, numbers in re.findall(r"([A-Za-z])([^A-Za-z]*)", path):
        n = [float(x) for x in re.findall(r"-?\d*\.?\d+", numbers)]
        if command.upper() == "V":
            steps = [(0 if command == "v" else at[0], y) for y in n]
        elif command.upper() in "ML":
            steps = list(zip(n[::2], n[1::2]))
        else:
            raise SystemExit(f"the logo uses {command}")
        for x, y in steps:
            relative = command.islower()
            at = (at[0] + x, at[1] + y) if relative else (x, y)
            out.append(at)
    return out


def draw(svg, size):
    rect, line, dot = (attributes(svg, t) for t in ("rect", "path", "circle"))
    whole = size * FINE
    unit = whole / float(rect["width"])
    corners = [(x * unit, y * unit) for x, y in points(line["d"])]
    width = float(line["stroke-width"]) * unit
    if size <= 24:
        # Whole pixels keep the thin lines sharp.
        width = round(width / FINE) * FINE
        shift = width / 2 % FINE
        corners = [(round((x - shift) / FINE) * FINE + shift, y) for x, y in corners]

    image = Image.new("RGBA", (whole, whole))
    pen = ImageDraw.Draw(image)
    pen.rounded_rectangle((0, 0, whole - 1, whole - 1), float(rect["rx"]) * unit, rect["fill"])
    pen.line(corners, line["stroke"], round(width))

    def disc(x, y, r):
        pen.ellipse((x - r, y - r, x + r, y + r), "#fff")

    for x, y in corners:
        disc(x, y, width / 2)
    # At the smallest sizes the dot would only run into the lines.
    if size > 20:
        disc(*(float(dot[k]) * unit for k in ("cx", "cy", "r")))
    # Averages with the transparent corners weighted by alpha, so the edge has no dark rim.
    return image.convert("RGBa").resize((size, size), Image.BOX).convert("RGBA")


def main(logo, target):
    svg = open(logo, encoding="utf-8").read()
    files = []
    for size in SIZES:
        data = io.BytesIO()
        draw(svg, size).save(data, "PNG", optimize=True)
        files.append(data.getvalue())
    at = 6 + 16 * len(files)
    table = struct.pack("<3H", 0, 1, len(files))
    for size, data in zip(SIZES, files):
        table += struct.pack("<4B2H2I", size % 256, size % 256, 0, 0, 1, 32, len(data), at)
        at += len(data)
    with open(target, "wb") as f:
        f.write(table + b"".join(files))


main(*sys.argv[1:])
