#!/usr/bin/env bash
# Packs target/release/vibelens as an AppImage: one file that runs without installing.
# Needs APPIMAGETOOL (https://github.com/AppImage/appimagetool) and RUNTIME (https://github.com/AppImage/type2-runtime).
set -euo pipefail
cd "$(dirname "$0")/.."

mkdir -p target
app=$(mktemp -d target/appimage.XXXXXX)
chmod 755 "$app"
name=io.github.awperati.vibelens
install -Dm755 target/release/vibelens "$app/usr/bin/vibelens"
install -Dm644 "packaging/$name.desktop" "$app/usr/share/applications/$name.desktop"
install -Dm644 assets/logo/vibelens-256.png "$app/usr/share/icons/hicolor/256x256/apps/vibelens.png"
install -Dm644 LICENSE "$app/usr/share/licenses/vibelens/LICENSE"
install -Dm644 assets/fonts/OFL.txt "$app/usr/share/licenses/vibelens/OFL.txt"
ln -s usr/bin/vibelens "$app/AppRun"
ln -s "usr/share/applications/$name.desktop" "$app/$name.desktop"
ln -s usr/share/icons/hicolor/256x256/apps/vibelens.png "$app/vibelens.png"
ln -s vibelens.png "$app/.DirIcon"
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$APPIMAGETOOL" --no-appstream --runtime-file "$RUNTIME" \
    "$app" target/VibeLens-linux-x86_64.AppImage
