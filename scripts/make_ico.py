"""Packs the app icon into assets/icon.ico, for the Windows executable. Needs macOS (sips)."""
import os, struct, subprocess, sys, tempfile

SIZES = [16, 24, 32, 48, 64, 256]
here = os.path.dirname(os.path.abspath(__file__))
out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(here, "..", "assets", "icon.ico")

images = []
with tempfile.TemporaryDirectory() as tmp:
    full = os.path.join(tmp, "icon.png")
    subprocess.run([sys.executable, os.path.join(here, "make_icon.py"), full], check=True)
    for size in SIZES:
        path = os.path.join(tmp, f"{size}.png")
        subprocess.run(
            ["sips", "-z", str(size), str(size), full, "--out", path],
            check=True,
            stdout=subprocess.DEVNULL,
        )
        with open(path, "rb") as f:
            images.append(f.read())

# A header, one directory entry per image, then the images, each stored as a PNG.
offset = 6 + 16 * len(images)
ico = struct.pack("<HHH", 0, 1, len(images))
for size, data in zip(SIZES, images):
    ico += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(data), offset)
    offset += len(data)
with open(out, "wb") as f:
    f.write(ico + b"".join(images))
