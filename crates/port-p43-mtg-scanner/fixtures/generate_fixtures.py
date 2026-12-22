#!/usr/bin/env python3
"""Generate clean-room BMP scan fixtures for port-p43-mtg-scanner.

Images are authored here from the crate's own 5x7 bitmap font and regression
manifest. No upstream image, Tesseract model, or fixture is copied.
"""
import json
import struct
from pathlib import Path

HERE = Path(__file__).resolve().parent
FONT = json.loads((HERE / "font_5x7.json").read_text())
MANIFEST = json.loads((HERE / "regression" / "manifest.json").read_text())
WIDTH, HEIGHT = 360, 120


def blank():
    return [[0] * WIDTH for _ in range(HEIGHT)]


def put(bitmap, x, y):
    if 0 <= x < WIDTH and 0 <= y < HEIGHT:
        bitmap[y][x] = 1


def draw_text(bitmap, text, x0, y0, scale):
    x = x0
    for ch in text.upper():
        glyph = FONT.get(ch)
        if glyph is None:
            x += 6 * scale
            continue
        for row, bits in enumerate(glyph):
            for col, b in enumerate(bits):
                if b == "1":
                    for dy in range(scale):
                        for dx in range(scale):
                            put(bitmap, x + col * scale + dx, y0 + row * scale + dy)
        x += 6 * scale
    return x


def draw_border(bitmap):
    for x in range(WIDTH):
        for y in (0, 1, HEIGHT - 2, HEIGHT - 1):
            bitmap[y][x] = 1
    for y in range(HEIGHT):
        for x in (0, 1, WIDTH - 2, WIDTH - 1):
            bitmap[y][x] = 1


def write_bmp(path, bitmap):
    row_bytes = ((WIDTH + 31) // 32) * 4
    image = bytearray()
    for y in range(HEIGHT - 1, -1, -1):
        row = bytearray(row_bytes)
        for x in range(WIDTH):
            if bitmap[y][x]:
                row[x // 8] |= 0x80 >> (x % 8)
        image.extend(row)
    palette = bytes([255, 255, 255, 0, 0, 0, 0, 0])
    offset = 14 + 40 + len(palette)
    filesize = offset + len(image)
    header = struct.pack("<2sIHHI", b"BM", filesize, 0, 0, offset)
    dib = struct.pack("<IiiHHIIiiII", 40, WIDTH, HEIGHT, 1, 1, 0, len(image), 2835, 2835, 2, 2)
    path.write_bytes(header + dib + palette + bytes(image))


def main():
    for fixture in MANIFEST["fixtures"]:
        bitmap = blank()
        draw_text(bitmap, fixture["text"], 24, 40, 3)
        out = HERE / fixture["image"]
        out.parent.mkdir(parents=True, exist_ok=True)
        write_bmp(out, bitmap)
        print(f"wrote {out.relative_to(HERE)}")


if __name__ == "__main__":
    main()
