#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

binary=target/release/gridloom-desktop
lipo "$binary" -verify_arch arm64
version=$(cargo metadata --locked --no-deps --format-version 1 |
    jq -er '.packages[] | select(.name == "gridloom-desktop") | .version')
mkdir -p target/dist
stage=$(mktemp -d target/macos.XXXXXXXX)
contents="$stage/image/GridLoom.app/Contents"
icons="$stage/GridLoom.iconset"
mkdir -p "$contents/MacOS" "$contents/Resources" "$icons"
install -m 755 "$binary" "$contents/MacOS/GridLoom"
cp LICENSE.md assets/fonts/OFL.txt "$contents/Resources/"
ln -s /Applications "$stage/image/Applications"

for size in 16 32 128 256 512; do
    sips -z "$size" "$size" assets/icon.png --out "$icons/icon_${size}x${size}.png" >/dev/null
    if (( size < 512 )); then
        sips -z "$((size * 2))" "$((size * 2))" assets/icon.png \
            --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
    fi
done
iconutil -c icns "$icons" -o "$contents/Resources/GridLoom.icns"

cat > "$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key><string>com.gridloom.desktop</string>
    <key>CFBundleName</key><string>GridLoom</string>
    <key>CFBundleExecutable</key><string>GridLoom</string>
    <key>CFBundleIconFile</key><string>GridLoom.icns</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
plutil -lint "$contents/Info.plist"
codesign --force --sign - "$stage/image/GridLoom.app"
codesign --verify --strict "$stage/image/GridLoom.app"

dmg=target/dist/GridLoom-macOS-arm64.dmg
hdiutil create -ov -volname GridLoom -srcfolder "$stage/image" -format UDZO "$dmg"
hdiutil verify "$dmg"
