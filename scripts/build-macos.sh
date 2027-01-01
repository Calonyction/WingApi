#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."

app="target/WingApi.app"
python3 scripts/release_build.py "$app/Contents/Resources/Licenses"
assets=crates/wingapi-desktop/assets
icons=target/WingApi.iconset
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$icons"
install -m 755 target/release/wingapi-desktop "$app/Contents/MacOS/WingApi"
install -m 755 target/release/wingapi "$app/Contents/MacOS/wingapi-cli"
codesign --force --sign - "$app/Contents/MacOS/wingapi-cli"
install -m 644 "$assets/Info.plist" "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"

for size in 16 32 128 256 512; do
    for scale in 1 2; do
        pixels=$((size * scale))
        name="icon_${size}x${size}"
        if [[ "$scale" == 2 ]]; then name="${name}@2x"; fi
        sips -s format png -z "$pixels" "$pixels" "$assets/WingApi.svg" --out "$icons/$name.png" >/dev/null
    done
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/WingApi.icns"
# 本机临时签名，不安装到系统目录。
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
printf '已生成 %s/%s\n' "$PWD" "$app"
