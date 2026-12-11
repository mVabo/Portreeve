#!/bin/sh
# Builds target/Portreeve.app. Pass --install to also copy it into /Applications.
set -eu
cd "$(dirname "$0")/.."
# PORTREEVE_BIN names a binary built elsewhere (the release workflow's
# universal one); otherwise build for this machine.
bin=${PORTREEVE_BIN:-target/release/portreeve}
[ -n "${PORTREEVE_BIN:-}" ] || cargo build --release

if [ ! -f assets/icon.icns ]; then
    tmp=$(mktemp -d)
    python3 scripts/make_icon.py "$tmp/icon.png"
    mkdir "$tmp/icon.iconset"
    for s in 16 32 128 256 512; do
        sips -z $s $s "$tmp/icon.png" --out "$tmp/icon.iconset/icon_${s}x${s}.png" >/dev/null
        d=$((s * 2))
        sips -z $d $d "$tmp/icon.png" --out "$tmp/icon.iconset/icon_${s}x${s}@2x.png" >/dev/null
    done
    iconutil -c icns "$tmp/icon.iconset" -o assets/icon.icns
    rm -rf "$tmp"
fi

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app=target/Portreeve.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin" "$app/Contents/MacOS/portreeve"
cp assets/icon.icns "$app/Contents/Resources/icon.icns"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Portreeve</string>
    <key>CFBundleDisplayName</key><string>Portreeve</string>
    <key>CFBundleIdentifier</key><string>dev.portreeve.app</string>
    <key>CFBundleExecutable</key><string>portreeve</string>
    <key>CFBundleIconFile</key><string>icon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>12.0</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
PLIST
codesign --force --sign - "$app" >/dev/null 2>&1 || echo "warning: ad-hoc signing failed"
echo "Built $app"

if [ "${1:-}" = "--install" ]; then
    rm -rf /Applications/Portreeve.app
    cp -R "$app" /Applications/Portreeve.app
    echo "Installed /Applications/Portreeve.app"
fi
