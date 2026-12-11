#!/bin/sh
# Takes the README's pictures: every page in light and dark, plus the
# translucent "glass" look, against the demo engine (never real containers).
# macOS only. The window keeps coming to the front while this runs (~7 min).
#
#   scripts/demo-engine.sh up
#   scripts/screenshots.sh [wallpaper image]     # default: the system wallpaper
#   scripts/demo-engine.sh down
set -eu
cd "$(dirname "$0")/.."
out=docs/screenshots
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
wallpaper=${1:-/System/Library/CoreServices/DefaultDesktop.heic}

cargo build --release
sips -s format jpeg -s formatOptions 90 "$wallpaper" --resampleWidth 2560 --out "$work/wall.jpg" >/dev/null

# A picture of a window leaves out the blur macOS puts behind translucent
# windows, so a blurred copy of the wallpaper is laid behind it instead.
cat > "$work/blur.swift" <<'SWIFT'
import AppKit
import CoreImage
let a = CommandLine.arguments
let input = CIImage(contentsOf: URL(fileURLWithPath: a[1]))!
let blurred = input.clampedToExtent().applyingGaussianBlur(sigma: 36).cropped(to: input.extent)
let rep = NSBitmapImageRep(ciImage: blurred)
try! rep.representation(using: .jpeg, properties: [.compressionFactor: 0.9])!.write(to: URL(fileURLWithPath: a[2]))
SWIFT
swift "$work/blur.swift" "$work/wall.jpg" "$work/wall-blur.jpg" 2>/dev/null

for variant in light dark light-glass dark-glass; do
    theme=${variant%-glass}
    glass=false
    [ "$variant" != "$theme" ] && glass=true
    cat > "$work/$variant.toml" <<TOML
[general]
default_engine = "Docker Engine"
auto_fallback = false

[appearance]
theme = "$theme"
accent = "orange"
glass = $glass
glass_strength = 38

[topology]
intro_done = true

[[engine]]
name = "Docker Engine"
kind = "docker"
host = "tcp://127.0.0.1:23750"
TOML
    PORTREEVE_CONFIG="$work/$variant.toml" target/release/portreeve \
        --shots "$work/$variant" --backdrop "$work/wall.jpg" --backdrop-blur "$work/wall-blur.jpg"
    mkdir -p "$out/$variant"
    for png in "$work/$variant"/*.png; do
        sips -s format jpeg -s formatOptions 82 "$png" \
            --out "$out/$variant/$(basename "${png%.png}").jpg" >/dev/null
    done
done
du -sh "$out"
