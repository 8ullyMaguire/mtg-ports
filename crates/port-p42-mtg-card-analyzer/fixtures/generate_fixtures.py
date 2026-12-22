#!/usr/bin/env python3
"""Generate the clean-room BMP fixture card images for port-p42-mtg-card-analyzer.

The images are authored here from the committed 5x7 bitmap font and regression
manifest. No upstream image, OCR model or fixture is copied.
"""
import json
import struct
from pathlib import Path

HERE = Path(__file__).resolve().parent
FONT = json.loads((HERE / "font_5x7.json").read_text())
MANIFEST = json.loads((HERE / "regression" / "manifest.json").read_text())
WIDTH, HEIGHT = 420, 560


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
            x += 4 * scale
            continue
        if ch == " ":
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
    # BMP rows are bottom-up; bit 1 means palette index 1 (black).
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
    dib = struct.pack(
        "<IiiHHIIiiII",
        40, WIDTH, HEIGHT, 1, 1, 0, len(image), 2835, 2835, 2, 2
    )
    path.write_bytes(header + dib + palette + bytes(image))


def main():
    for fixture in MANIFEST["fixtures"]:
        bitmap = blank()
        draw_border(bitmap)
        draw_text(bitmap, fixture["expected_title_text"], 24, 28, 3)
        draw_text(bitmap, fixture["expected_type_line"], 24, 258, 2)
        draw_text(
            bitmap,
            f'{fixture["expected_set_code"]} {fixture["expected_collector_number"]} '
            f'{fixture["expected_rarity"][0].upper()}',
            24,
            500,
            2,
        )
        out = HERE / fixture["image"]
        out.parent.mkdir(parents=True, exist_ok=True)
        write_bmp(out, bitmap)
        print(f"wrote {out.relative_to(HERE)}")


if __name__ == "__main__":
    main()
