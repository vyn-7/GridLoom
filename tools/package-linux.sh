#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

binary="$PWD/target/release/gridloom-desktop"
version=$(cargo metadata --locked --no-deps --format-version 1 | jq -er '.packages[] | select(.name == "gridloom-desktop").version')
[[ $(dpkg --print-architecture) == amd64 ]] || { echo 'Expected an amd64 host' >&2; exit 1; }
mkdir -p target/dist
stage=$(mktemp -d "$PWD/target/deb.XXXXXXXX")
root="$stage/gridloom"
install -Dm755 "$binary" "$root/usr/bin/gridloom"
install -Dm644 assets/icon.png "$root/usr/share/icons/hicolor/512x512/apps/gridloom.png"
install -Dm644 LICENSE.md "$root/usr/share/doc/gridloom/copyright"
install -Dm644 assets/fonts/OFL.txt "$root/usr/share/doc/gridloom/OFL.txt"
mkdir -p "$root/usr/share/applications" "$root/DEBIAN" "$stage/debian"
desktop="$root/usr/share/applications/gridloom.desktop"
cat > "$desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=GridLoom
Comment=Edit spreadsheets and inspect Excel workbooks
Exec=gridloom
Icon=gridloom
Terminal=false
Categories=Office;Spreadsheet;
DESKTOP
desktop-file-validate "$desktop"

# Derive ABI requirements from the actual binary on the build host.
printf 'Source: gridloom\n\nPackage: gridloom\nArchitecture: amd64\n' > "$stage/debian/control"
deps=$(cd "$stage" && dpkg-shlibdeps -O "$root/usr/bin/gridloom")
[[ $deps == shlibs:Depends=?* ]]
cat > "$root/DEBIAN/control" <<CONTROL
Package: gridloom
Version: $version
Architecture: amd64
Section: editors
Priority: optional
Maintainer: GridLoom contributors <vyn-7@users.noreply.github.com>
Homepage: https://github.com/vyn-7/gridloom
Depends: ${deps#shlibs:Depends=}, libgl1, libxkbcommon0
Description: Local spreadsheet editor and Excel workbook inspector
 Edit XLSX copies and inspect formula dependencies without executing macros.
CONTROL
dpkg-deb --root-owner-group --build "$root" target/dist/GridLoom-Linux-amd64.deb
