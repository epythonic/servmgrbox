#!/usr/bin/env bash
# Запускает серверные скрипты записи из src-tauri/src/scripts/ в одноразовых
# контейнерах: на BusyBox (Alpine) и на GNU coreutils (Debian). Это те же
# файлы, которые приложение отправляет на сервер.
#
#   ./scripts/test-remote-writes.sh
#
# Нужен Docker. Первый запуск скачивает alpine и debian и собирает небольшой
# образ Debian с cron, acl и libcap2-bin, поэтому один раз нужна сеть. Сами контейнеры
# работают без доступа к сети и удаляются после прогона.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
debian_image=servmgrbox-test-debian:2

if ! docker image inspect "$debian_image" >/dev/null 2>&1; then
  echo "Building $debian_image (once)..."
  docker build -q -t "$debian_image" - <<'DOCKERFILE' >/dev/null
FROM debian:stable-slim
RUN apt-get update && apt-get install -y --no-install-recommends cron acl libcap2-bin && rm -rf /var/lib/apt/lists/*
DOCKERFILE
fi

status=0
for image in alpine:3 "$debian_image"; do
  for scenarios in "$root"/scripts/remote-writes/*-scenarios.sh; do
    echo
    echo "== $(basename "$scenarios") on $image"
    # Сценарии без /proc сами закрывают его пустой файловой системой, для
    # этого контейнеру нужно право монтировать. Профиль AppArmor, который Docker
    # ставит на Ubuntu, запрещает монтирование и с этим правом.
    extra=
    case "$scenarios" in *noproc-scenarios.sh) extra="--cap-add SYS_ADMIN --security-opt apparmor=unconfined" ;; esac
    # shellcheck disable=SC2086
    docker run --rm --network none $extra --tmpfs /small:size=64k,mode=1777 \
      -v "$root/src-tauri/src/scripts:/scripts:ro" \
      -v "$root/scripts/remote-writes:/helpers:ro" \
      -v "$scenarios:/scenarios.sh:ro" \
      "$image" sh /scenarios.sh || status=1
  done
done

echo
if [ "$status" -eq 0 ]; then echo "All scenarios passed."; else echo "Some scenarios FAILED."; fi
exit "$status"
