#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."

app="target/Wapi.app"
python3 scripts/release_build.py "$app/Contents/Resources/Licenses"
assets=crates/wapi-desktop/assets
icons=target/Wapi.iconset
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$icons"
install -m 755 target/release/wapi-desktop "$app/Contents/MacOS/Wapi"
install -m 755 target/release/wapi "$app/Contents/MacOS/wapi-cli"
codesign --force --sign - "$app/Contents/MacOS/wapi-cli"
install -m 644 "$assets/Info.plist" "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"

for size in 16 32 128 256 512; do
    for scale in 1 2; do
        pixels=$((size * scale))
        name="icon_${size}x${size}"
        if [[ "$scale" == 2 ]]; then name="${name}@2x"; fi
        sips -s format png -z "$pixels" "$pixels" "$assets/Wapi.svg" --out "$icons/$name.png" >/dev/null
    done
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/Wapi.icns"
# 本机临时签名，不安装到系统目录。
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
printf '已生成 %s/%s\n' "$PWD" "$app"
