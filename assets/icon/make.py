"""Makes every other form of the logo from logo.svg, also tray/ next to it. Usage: make.py <logo.svg> [folder]
Needs Pillow. Every size is drawn on its own, so none is a blurred copy of another."""
import io
import os
import re
import struct
import sys

from PIL import Image, ImageChops, ImageDraw

SIZES = (16, 20, 24, 32, 40, 48, 64, 256)
FINE = 16  # subpixels per pixel
DARK = "#0F0F12"


def attributes(svg, tag):
    return dict(re.findall(r'([\w-]+)="([^"]*)"', re.search(rf"<{tag} ([^>]*)/>", svg)[1]))


def shapes(path):
    """Closed shapes of the path. Only what the logo uses: absolute M, L, Q and Z."""
    out = []
    for command, numbers in re.findall(r"([A-Za-z])([^A-Za-z]*)", path):
        n = [float(x) for x in re.findall(r"-?\d*\.?\d+", numbers)]
        pairs = list(zip(n[::2], n[1::2]))
        if command == "M":
            out.append(pairs)
        elif command == "L":
            out[-1] += pairs
        elif command == "Q":
            for b, c in zip(pairs[::2], pairs[1::2]):
                a = out[-1][-1]
                for t in (i / 12 for i in range(1, 13)):
                    out[-1].append(tuple((1 - t) ** 2 * p + 2 * t * (1 - t) * q + t * t * r for p, q, r in zip(a, b, c)))
        elif command != "Z":
            raise SystemExit(f"the logo uses {command}")
    return out


def sharp(x, edges, unit):
    """Moves x so that the upright edges fall on whole pixels, and what is between them follows."""
    for a, b in zip(edges, edges[1:]):
        if a <= x <= b:
            to_a, to_b = round(a * unit), round(b * unit)
            return (to_a + (x - a) / (b - a) * (to_b - to_a)) / unit


def draw(svg, size, square=False):
    """The symbol on its tile."""
    rect, symbol = attributes(svg, "rect"), attributes(svg, "path")
    side = float(rect["width"])
    whole = size * FINE
    outer, *holes = shapes(symbol["d"])
    hole = holes[0] if holes else outer[:1] * 2
    if size <= 20:
        # Here the badge around the triangle would be thinner than a pixel.
        x, y = ((min(c) + max(c)) / 2 for c in zip(*hole))
        hole = [(x + (a - x) * 0.88, y + (b - y) * 0.88) for a, b in hole]
    if size <= 24:
        left, right = min(x for x, _ in outer), max(x for x, _ in outer)
        edges = (0, left, min(x for x, _ in hole), right, side)
        outer, hole = ([(sharp(x, edges, size / side), y) for x, y in s] for s in (outer, hole))

    image = Image.new("RGBA", (whole, whole))
    radius = 0 if square else float(rect["rx"]) * whole / side
    ImageDraw.Draw(image).rounded_rectangle((0, 0, whole - 1, whole - 1), radius, rect["fill"])
    masks = []
    for shape in (outer, hole):
        masks.append(Image.new("L", image.size))
        ImageDraw.Draw(masks[-1]).polygon([(x * whole / side, y * whole / side) for x, y in shape], 255)
    image.paste(symbol["fill"], (0, 0), ImageChops.subtract(*masks))
    # Averages with the transparent corners weighted by alpha, so the edge has no dark rim.
    return image.convert("RGBa").resize((size, size), Image.BOX).convert("RGBA")


def draw_tray(svg, state):
    """The 32-pixel icon of the notification area: the badge without the triangle, which the mark of the state
    would cut in half."""
    size, whole = 32, 32 * FINE
    base = draw(re.sub(r"(Z)M[^Z]*Z", r"\1", svg), size).resize((whole, whole), Image.NEAREST)
    pen = ImageDraw.Draw(base)

    def disc(radius, color):
        pen.ellipse([(22.75 + r) * FINE for r in (-radius, -radius, radius, radius)], color)

    if state == "error":
        shape = [(x * FINE, y * FINE) for x, y in ((22, 11.5), (31, 31), (13, 31))]
        pen.line(shape + shape[:2], DARK, 4 * FINE, "curve")
        pen.polygon(shape, "#FBBF24")
        pen.rounded_rectangle([v * FINE for v in (21, 18, 23, 25)], FINE, DARK)
        pen.ellipse([v * FINE for v in (20.8, 26.6, 23.2, 29)], DARK)
    else:
        disc(10.5, DARK)
        disc(9, "#EF4444" if state == "rec" else "#D4D4DC")
        if state == "idle":
            disc(5, "#3F3F46")
    return base.convert("RGBa").resize((size, size), Image.BOX).convert("RGBA")


def write_ico(svg, target, sizes):
    files = []
    for size in sizes:
        data = io.BytesIO()
        draw(svg, size).save(data, "PNG", optimize=True)
        files.append(data.getvalue())
    at = 6 + 16 * len(files)
    table = struct.pack("<3H", 0, 1, len(files))
    for size, data in zip(sizes, files):
        table += struct.pack("<4B2H2I", size % 256, size % 256, 0, 0, 1, 32, len(data), at)
        at += len(data)
    with open(target, "wb") as f:
        f.write(table + b"".join(files))


def main(logo, folder=os.path.dirname(os.path.abspath(__file__))):
    with open(logo, encoding="utf-8") as f:
        svg = f.read()
    web = os.path.join(folder, "web")
    os.makedirs(web, exist_ok=True)

    def write(name, text):
        with open(os.path.join(folder, name), "w", encoding="utf-8", newline="\n") as f:
            f.write(text)

    write_ico(svg, os.path.join(folder, "medalcraft.ico"), SIZES)
    draw(svg, 512).save(os.path.join(folder, "medalcraft-512.png"), optimize=True)
    # The symbol alone: the tile goes, the colour changes.
    bare = re.sub(r"<rect [^>]*/>", "", svg)
    for name, color in (("violet", attributes(svg, "rect")["fill"]), ("white", "#fff"), ("dark", DARK)):
        write(f"symbol-{name}.svg", bare.replace('fill="#fff"', f'fill="{color}"'))

    for state in ("idle", "rec", "error"):
        draw_tray(svg, state).save(os.path.join(os.path.dirname(logo), "tray", f"{state}.png"), optimize=True)

    write("web/icon.svg", svg)
    write_ico(svg, os.path.join(web, "favicon.ico"), (16, 32, 48))
    # iOS rounds the corners by itself and paints transparent ones black.
    draw(svg, 180, square=True).convert("RGB").save(os.path.join(web, "apple-touch-icon.png"), optimize=True)


if __name__ == "__main__":
    main(*sys.argv[1:])
