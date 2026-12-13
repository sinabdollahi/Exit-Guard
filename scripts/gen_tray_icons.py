#!/usr/bin/env python3
"""Generate placeholder template tray icons (black on transparent). Task 15 replaces them."""
import math, struct, zlib, os

OUT = os.path.join(os.path.dirname(__file__), "..", "app", "src-tauri", "icons")

def shield(x, y, s=1.0):
    x, y = 0.5 + (x - 0.5) / s, 0.5 + (y - 0.5) / s
    if not 0.08 <= y <= 0.95: return False
    hw = 0.38 if y < 0.5 else 0.38 * math.sqrt((0.95 - y) / 0.45)
    return abs(x - 0.5) <= hw

def seg(x, y, a, b, r):
    (ax, ay), (bx, by) = a, b
    dx, dy = bx - ax, by - ay
    t = max(0, min(1, ((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)))
    return math.hypot(x - ax - t * dx, y - ay - t * dy) <= r

def shape(kind, x, y):
    if kind == "disabled":
        return shield(x, y) and not shield(x, y, 0.72)
    if not shield(x, y): return False
    if kind == "allowed":
        cut = seg(x, y, (0.33, 0.48), (0.46, 0.62), 0.045) or seg(x, y, (0.46, 0.62), (0.68, 0.36), 0.045)
    else:
        cut = seg(x, y, (0.5, 0.28), (0.5, 0.52), 0.05) or math.hypot(x - 0.5, y - 0.66) <= 0.06
    return not cut

def png(n, kind):
    ss = 4
    rows = []
    for j in range(n):
        row = bytearray([0])
        for i in range(n):
            c = sum(shape(kind, (i + (a + .5) / ss) / n, (j + (b + .5) / ss) / n) for a in range(ss) for b in range(ss))
            row += bytes([0, 0, 0, round(255 * c / ss / ss)])
        rows.append(bytes(row))
    def chunk(t, d):
        c = struct.pack(">I", len(d)) + t + d
        return c + struct.pack(">I", zlib.crc32(t + d))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", n, n, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(b"".join(rows))) + chunk(b"IEND", b""))

for kind in ("allowed", "blocked", "disabled"):
    for n, suf in ((18, ""), (36, "@2x")):
        with open(os.path.join(OUT, f"tray-{kind}{suf}.png"), "wb") as f:
            f.write(png(n, kind))
