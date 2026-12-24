#!/usr/bin/env bash
# Запускает сценарии скрипта включения файрвола из src-tauri/src/scripts/ в
# одноразовых контейнерах с UFW: на GNU coreutils (Debian) и на BusyBox
# (Alpine). Это тот же файл, который приложение отправляет на сервер.
#
#   ./scripts/test-firewall.sh
#
# Нужен Docker. Первый запуск собирает два небольших образа с ufw, поэтому
# один раз нужна сеть. Контейнеры работают без сети, получают право NET_ADMIN
# (без него правила файрвола не применить) и удаляются после прогона.
# firewalld здесь не проверяется: ему нужен systemd.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
debian_image=servmgrbox-test-firewall-debian:1
alpine_image=servmgrbox-test-firewall-alpine:1

if ! docker image inspect "$debian_image" >/dev/null 2>&1; then
  echo "Building $debian_image (once)..."
  docker build -q -t "$debian_image" - <<'DOCKERFILE' >/dev/null
FROM debian:stable-slim
RUN apt-get update && apt-get install -y --no-install-recommends ufw iptables && rm -rf /var/lib/apt/lists/*
DOCKERFILE
fi
if ! docker image inspect "$alpine_image" >/dev/null 2>&1; then
  echo "Building $alpine_image (once)..."
  docker build -q -t "$alpine_image" - <<'DOCKERFILE' >/dev/null
FROM alpine:3
RUN apk add --no-cache ufw
DOCKERFILE
fi

status=0
for image in "$alpine_image" "$debian_image"; do
  for scenarios in "$root"/scripts/firewall/*-scenarios.sh; do
    echo
    echo "== $(basename "$scenarios") on $image"
    docker run --rm --network none --cap-add NET_ADMIN \
      -v "$root/src-tauri/src/scripts:/scripts:ro" \
      -v "$scenarios:/scenarios.sh:ro" \
      "$image" sh /scenarios.sh || status=1
  done
done

echo
if [ "$status" -eq 0 ]; then echo "All scenarios passed."; else echo "Some scenarios FAILED."; fi
exit "$status"
