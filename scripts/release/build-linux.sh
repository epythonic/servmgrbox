#!/bin/bash
# Собирает установщики Linux (deb, rpm, AppImage) в контейнере и кладёт их вместе
# с контрольными суммами в release/linux-<архитектура>. На компьютер ничего не
# ставит; скачанные и собранные зависимости остаются в томе Docker.
#
# Запуск: scripts/release/build-linux.sh [amd64|arm64] [deb,rpm,appimage]
set -euo pipefail
cd "$(dirname "$0")/../.."

arch=${1:-amd64}
bundles=${2:-deb,rpm,appimage}
image=servmgrbox-release-linux:$arch
output=release/linux-$arch

node scripts/release/check-version.js
node scripts/release/licenses.js --check
npm run build

docker build --quiet --platform "linux/$arch" --tag "$image" --file scripts/release/linux.Dockerfile scripts/release
mkdir -p "$output"
# Исходники идут через stdin: сборка не видит и не может изменить папку проекта.
COPYFILE_DISABLE=1 tar --no-xattrs -cf - package.json package-lock.json LICENSE dist src-tauri/{Cargo.toml,Cargo.lock,build.rs,tauri.conf.json,capabilities,icons,resources,src} |
  docker run --rm --interactive --platform "linux/$arch" \
    --volume "servmgrbox-release-$arch:/cache" --volume "$PWD/$output:/output" \
    --volume "servmgrbox-release-registry:/usr/local/cargo/registry" --env CARGO_TARGET_DIR=/cache/target \
    "$image" bash -euc '
      mkdir -p /work && cd /work && tar xf -
      npm ci --ignore-scripts --no-audit --no-fund >/dev/null
      # Интерфейс уже собран снаружи: он от системы не зависит.
      built=/cache/target/release/bundle
      rm -rf "$built"
      if ! npx tauri build --bundles '"$bundles"' --config "{\"build\":{\"beforeBuildCommand\":\"\"}}"; then
        # Под эмуляцией (Mac с Apple Silicon) ядро не узнаёт AppImage: в
        # заголовке ELF стоят лишние байты. Tauri стирает их у linuxdeploy, но
        # не у его дополнения. Папка приложения к этому времени готова, и
        # упаковка заканчивается здесь теми же инструментами.
        cd "$built/appimage"
        dd if=/dev/zero of=tools/linuxdeploy-plugin-appimage.AppImage bs=1 count=3 seek=8 conv=notrunc status=none
        version=$(node -p "require(\"/work/package.json\").version")
        PATH=$PWD/tools:$PATH ARCH=$(uname -m) OUTPUT=$PWD/servmgrbox_${version}_'"$arch"'.AppImage \
          tools/linuxdeploy-*-"$(uname -m)".AppImage --verbosity 2 --appdir servmgrbox.AppDir --plugin gtk --output appimage
      fi
      rm -f /output/*
      find "$built" -maxdepth 2 -type f \( -name "*.deb" -o -name "*.rpm" -o -name "*.AppImage" \) -exec cp {} /output/ \;
      cd /output && sha256sum * > SHA256SUMS'
ls -l "$output"
