#!/usr/bin/env bash
# Запускает сценарии скриптов учётных записей из src-tauri/src/scripts/ в
# одноразовых контейнерах: на BusyBox (Alpine) и на shadow-utils (Debian). Это
# те же файлы, которые приложение отправляет на сервер. Что стало со входом
# после создания, блокировки и смены пароля, проверяют настоящие
# SSH-соединения внутри контейнера (login-scenarios.sh).
#
#   ./scripts/test-accounts.sh
#
# Нужен Docker. Первый запуск собирает образы с sshd, поэтому один раз нужна
# сеть. Контейнеры работают без сети и без доступа к файлам этого компьютера,
# кроме самих скриптов (только чтение), и удаляются после прогона.
# Право SYS_ADMIN нужно одному сценарию: он монтирует tmpfs внутри контейнера.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
logs="$(mktemp -d)"
trap 'rm -r "$logs"' EXIT

alpine_image=servmgrbox-test-accounts-alpine:1
debian_image=servmgrbox-test-accounts-debian:1
if ! docker image inspect "$alpine_image" >/dev/null 2>&1; then
  echo "Building $alpine_image (once)..."
  docker build -q -t "$alpine_image" - <<'DOCKERFILE' >/dev/null
FROM alpine:3
RUN apk add --no-cache openssh sshpass
DOCKERFILE
fi
if ! docker image inspect "$debian_image" >/dev/null 2>&1; then
  echo "Building $debian_image (once)..."
  docker build -q -t "$debian_image" - <<'DOCKERFILE' >/dev/null
FROM debian:stable-slim
RUN apt-get update && apt-get install -y --no-install-recommends openssh-server openssh-client sshpass && rm -rf /var/lib/apt/lists/*
DOCKERFILE
fi

# run IMAGE SCENARIOS LOG: один набор сценариев на одном образе
run() {
  docker run --rm --network none --cap-add SYS_ADMIN --security-opt apparmor=unconfined \
    -v "$root/src-tauri/src/scripts:/scripts:ro" \
    -v "$root/scripts/accounts/$2-scenarios.sh:/scenarios.sh:ro" \
    "$1" sh /scenarios.sh >"$3" 2>&1
}

# Прогоны независимы, поэтому идут одновременно.
status=0
run "$alpine_image" account "$logs/alpine-account" & first=$!
run "$debian_image" account "$logs/debian-account" & second=$!
run "$alpine_image" login "$logs/alpine-login" & third=$!
run "$debian_image" login "$logs/debian-login" & fourth=$!
for job in "$first" "$second" "$third" "$fourth"; do wait "$job" || status=1; done
for name in alpine-account debian-account alpine-login debian-login; do
  echo
  echo "== $name"
  cat "$logs/$name"
done

echo
if [ "$status" -eq 0 ]; then echo "All scenarios passed."; else echo "Some scenarios FAILED."; fi
exit "$status"
