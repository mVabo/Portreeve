"""Draws the app icon (stacked containers on a violet tile) as a 1024px PNG. No dependencies."""
import struct, sys, zlib

N = 1024

def rrect(x, y, cx, cy, hw, hh, r):
    """Signed distance to a rounded rectangle; negative inside."""
    dx, dy = abs(x - cx) - (hw - r), abs(y - cy) - (hh - r)
    outside = (max(dx, 0) ** 2 + max(dy, 0) ** 2) ** 0.5
    return outside + min(max(dx, dy), 0) - r

def cover(d):
    return min(1.0, max(0.0, 0.5 - d))

# (cx, cy, half-width, half-height, radius): two boxes below, one on top.
BOXES = [(372, 640, 128, 96, 26), (652, 640, 128, 96, 26), (512, 408, 128, 96, 26)]

rows = bytearray()
for y in range(N):
    rows.append(0)
    t = y / N
    top, bottom = (167, 139, 250), (109, 40, 217)
    base = [top[i] + (bottom[i] - top[i]) * t for i in range(3)]
    for x in range(N):
        px, py = x + 0.5, y + 0.5
        a = cover(rrect(px, py, 512, 512, 412, 412, 185))
        if a == 0:
            rows += b"\0\0\0\0"
            continue
        w = 0.0
        for (cx, cy, hw, hh, r) in BOXES:
            c = cover(rrect(px, py, cx, cy, hw, hh, r))
            if c:
                # Two vertical ribs, like a shipping container's corrugation.
                rib = max(cover(abs(px - (cx - 44)) - 9), cover(abs(px - (cx + 44)) - 9))
                rib *= cover(abs(py - cy) - (hh - 34))
                w = max(w, c * (1 - 0.78 * rib))
        rgb = [int(base[i] + (255 - base[i]) * w) for i in range(3)]
        rows += bytes(rgb + [int(a * 255)])

def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", N, N, 8, 6, 0, 0, 0))
png += chunk(b"IDAT", zlib.compress(bytes(rows), 9)) + chunk(b"IEND", b"")
open(sys.argv[1], "wb").write(png)
