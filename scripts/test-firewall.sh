#!/usr/bin/env bash
# Запускает сценарии серверных скриптов файрвола из src-tauri/src/scripts/ в
# одноразовых контейнерах с UFW: на GNU coreutils (Debian) и на BusyBox
# (Alpine). Это те же файлы, которые приложение отправляет на сервер. Затем
# проверяет настоящими соединениями, что правила UFW и firewalld открывают и
# закрывают порт (scripts/firewall/real-connections.sh).
#
#   ./scripts/test-firewall.sh
#
# Нужен Docker. Первый запуск собирает образы с ufw и с firewalld, поэтому
# один раз нужна сеть. Контейнеры сценариев работают без сети, получают право
# NET_ADMIN (без него правила файрвола не применить) и удаляются после
# прогона. Скрипты firewalld сценариями не проверяются: ему нужен systemd; их
# проверяют живые тесты на сервере sbx-debian-firewalld. Проверке соединениями
# контейнер с systemd нужен тоже: где он не запускается, её часть о firewalld
# пропускается со словом SKIPPED.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
debian_image=servmgrbox-test-firewall-debian:1
alpine_image=servmgrbox-test-firewall-alpine:1
# Тот же образ, из которого scripts/alpine-ssh-test-servers.sh поднимает
# сервер sbx-debian-firewalld; пароль в нём общий для тестовых серверов.
firewalld_image=servmgrbox-test-firewalld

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
if ! docker image inspect "$firewalld_image" >/dev/null 2>&1; then
  echo "Building $firewalld_image (once)..."
  docker build -q -t "$firewalld_image" --build-arg PASSWORD=servmgrbox123 \
    "$root/scripts/debian-firewalld" >/dev/null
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

"$root/scripts/firewall/real-connections.sh" "$alpine_image" "$firewalld_image" || status=1

echo
if [ "$status" -eq 0 ]; then echo "All scenarios passed."; else echo "Some scenarios FAILED."; fi
exit "$status"
