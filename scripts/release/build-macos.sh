#!/bin/bash
# Собирает установщик macOS для Intel и Apple Silicon сразу и кладёт его вместе с
# контрольной суммой в release/macos. Приложение подписано только ad-hoc: для
# раздачи без предупреждения системы нужны Developer ID и нотариальная проверка.
#
# Запуск: scripts/release/build-macos.sh
set -euo pipefail
cd "$(dirname "$0")/../.."

target=universal-apple-darwin
output=release/macos
bundle=src-tauri/target/$target/release/bundle

node scripts/release/check-version.js
node scripts/release/licenses.js --check
for part in aarch64-apple-darwin x86_64-apple-darwin; do
  rustup target list --installed | grep -qx "$part" || {
    echo "Install the Rust target first: rustup target add $part" >&2
    exit 1
  }
done

APPLE_SIGNING_IDENTITY=- npx tauri build --target "$target" --bundles app,dmg
codesign --verify --deep --strict "$bundle/macos/servmgrbox.app"
lipo -archs "$bundle/macos/servmgrbox.app/Contents/MacOS/servmgrbox"

version=$(node -p 'require("./package.json").version')
mkdir -p "$output"
cp "$bundle/dmg/servmgrbox_${version}_universal.dmg" "$output/"
(cd "$output" && shasum -a 256 "servmgrbox_${version}_universal.dmg" > SHA256SUMS)
ls -l "$output"
