#!/bin/sh
# macOS 用: ダブルクリックで起動できる「Flashcard Maker.app」を作る。
#
#   scripts/make-app.sh [作る場所]      (省略時は target/)
#   例: scripts/make-app.sh ~/Desktop
#
# リリースビルドをしてから、実行ファイルをアプリの中にコピーする。
# アプリを更新したいときは、もう一度このスクリプトを実行する。
set -eu

cd "$(dirname "$0")/.."
dest="${1:-target}"
app="$dest/Flashcard Maker.app"

cargo build --release

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/flashcard-maker "$app/Contents/MacOS/flashcard-maker"

# アイコン: assets/icon.png から各サイズを作って .icns にまとめる
iconset="$(mktemp -d)/AppIcon.iconset"
mkdir -p "$iconset"
for s in 16 32 128 256 512; do
    sips -z $s $s assets/icon.png --out "$iconset/icon_${s}x${s}.png" >/dev/null
    sips -z $((s * 2)) $((s * 2)) assets/icon.png --out "$iconset/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/AppIcon.icns"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>Flashcard Maker</string>
    <key>CFBundleDisplayName</key>
    <string>Flashcard Maker</string>
    <key>CFBundleIdentifier</key>
    <string>io.github.yuki5155.flashcard-maker</string>
    <key>CFBundleExecutable</key>
    <string>flashcard-maker</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>$version</string>
    <key>CFBundleVersion</key>
    <string>$version</string>
    <key>LSMinimumSystemVersion</key>
    <string>11.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
PLIST

# Finder と Dock に新しいアイコンを読み直させる
touch "$app"
echo "作成しました: $app"
