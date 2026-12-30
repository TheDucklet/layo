#!/usr/bin/env python3
"""
Generate crisp anti-aliased multi-resolution icons for Layo (pure Python stdlib, zero deps):
  - assets/layo.ico          (16, 24, 32, 48, 256 px PNG-in-ICO for Windows Explorer / Taskbar / Tray)
  - assets/layo_32.rgba      (32x32 RGBA raw pixels for tao window icon & tray)
  - assets/layo_paused_32.rgba (32x32 dimmed RGBA for paused tray state)
"""

import math
import struct
import zlib
from pathlib import Path


def render_icon_rgba(size: int, paused: bool = False) -> bytes:
    """Render an anti-aliased dark-graphite rounded square with bold white `L` and subtle dot."""
    buf = bytearray(size * size * 4)
    half = size * 0.5
    radius = size * 0.22
    inner = half - radius

    bg = (74, 74, 82) if paused else (22, 22, 26)
    rim = (104, 104, 114) if paused else (56, 56, 64)
    fg = (196, 196, 204) if paused else (255, 255, 255)
    dot_col = (140, 140, 150) if paused else (156, 156, 168)

    # Supersample 4x4 for razor-sharp edges at every DPI (16px..256px)
    ss = 4
    inv_ss = 1.0 / ss
    inv_n = 1.0 / (ss * ss)

    # Normalized glyph coordinates (0..1) matching assets/logo-light.svg
    # Vertical stem of L: x in [0.30, 0.44], y in [0.22, 0.78]
    # Bottom bar of L:    x in [0.30, 0.72], y in [0.66, 0.78]
    # Subtle indicator dot: center (0.68, 0.30), radius 0.075
    dot_cx, dot_cy, dot_r = 0.68, 0.30, 0.075

    for y in range(size):
        for x in range(size):
            ar = ag = ab = aa = 0.0
            for sy in range(ss):
                py = y + (sy + 0.5) * inv_ss
                ny = py / size
                for sx in range(ss):
                    px = x + (sx + 0.5) * inv_ss
                    nx = px / size

                    # Rounded-rect SDF
                    dx = abs(px - half) - inner
                    dy = abs(py - half) - inner
                    dist = math.hypot(max(dx, 0.0), max(dy, 0.0)) + min(max(dx, dy), 0.0) - radius
                    if dist > 0.0:
                        continue

                    in_l = (0.30 <= nx <= 0.44 and 0.22 <= ny <= 0.78) or (
                        0.30 <= nx <= 0.72 and 0.66 <= ny <= 0.78
                    )
                    in_dot = math.hypot(nx - dot_cx, ny - dot_cy) <= dot_r

                    if in_l:
                        c = fg
                    elif in_dot:
                        c = dot_col
                    elif dist > -(max(1.0, size * 0.035)):
                        c = rim
                    else:
                        c = bg

                    ar += c[0]
                    ag += c[1]
                    ab += c[2]
                    aa += 255.0

            if aa > 0.0:
                cnt = aa / 255.0
                r = int(round(ar / cnt))
                g = int(round(ag / cnt))
                b = int(round(ab / cnt))
                a = int(round(aa * inv_n))
            else:
                r = g = b = a = 0

            off = (y * size + x) * 4
            buf[off] = r
            buf[off + 1] = g
            buf[off + 2] = b
            buf[off + 3] = a

    return bytes(buf)


def encode_png(width: int, height: int, rgba: bytes) -> bytes:
    def chunk(tag: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    raw = bytearray()
    stride = width * 4
    for y in range(height):
        raw.append(0)  # filter type None
        raw.extend(rgba[y * stride : (y + 1) * stride])

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(bytes(raw), 9))
        + chunk(b"IEND", b"")
    )


def build_ico(sizes: list[int], paused: bool = False) -> bytes:
    pngs = []
    for sz in sizes:
        rgba = render_icon_rgba(sz, paused=paused)
        pngs.append((sz, encode_png(sz, sz, rgba)))

    header = struct.pack("<HHH", 0, 1, len(pngs))
    entries = bytearray()
    offset = 6 + 16 * len(pngs)
    blobs = bytearray()

    for sz, png in pngs:
        w = 0 if sz >= 256 else sz
        h = 0 if sz >= 256 else sz
        entries.extend(struct.pack("<BBBBHHII", w, h, 0, 0, 1, 32, len(png), offset))
        offset += len(png)
        blobs.extend(png)

    return header + bytes(entries) + bytes(blobs)


def main() -> None:
    assets = Path(__file__).resolve().parent.parent / "assets"
    assets.mkdir(parents=True, exist_ok=True)

    ico_bytes = build_ico([16, 24, 32, 48, 256], paused=False)
    (assets / "layo.ico").write_bytes(ico_bytes)

    rgba_32 = render_icon_rgba(32, paused=False)
    (assets / "layo_32.rgba").write_bytes(rgba_32)

    rgba_paused_32 = render_icon_rgba(32, paused=True)
    (assets / "layo_paused_32.rgba").write_bytes(rgba_paused_32)

    print(
        f"Generated layo.ico ({len(ico_bytes)} bytes), "
        f"layo_32.rgba ({len(rgba_32)} bytes), "
        f"layo_paused_32.rgba ({len(rgba_paused_32)} bytes)."
    )


if __name__ == "__main__":
    main()
