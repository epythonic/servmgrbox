#!/usr/bin/env bash
# Запускает сценарии скриптов, которые выясняют права до действия, в
# одноразовых контейнерах Alpine и Debian. Это те же файлы из
# src-tauri/src/scripts/, которые приложение отправляет на сервер.
#
#   ./scripts/test-access.sh
#
# Нужен Docker. Контейнеры работают без сети и без доступа к файлам этого
# компьютера, кроме самих скриптов (только чтение), и удаляются после прогона.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
logs="$(mktemp -d)"
trap 'rm -r "$logs"' EXIT

# run IMAGE LOG: все сценарии на одном образе
run() {
  docker run --rm --init --network none \
    -v "$root/src-tauri/src/scripts:/scripts:ro" \
    -v "$root/scripts/access/access-scenarios.sh:/scenarios.sh:ro" \
    "$1" sh /scenarios.sh >"$2" 2>&1
}

# Образы независимы, поэтому проверяются одновременно.
status=0
run alpine:3 "$logs/alpine" & alpine=$!
run debian:stable-slim "$logs/debian" & debian=$!
wait "$alpine" || status=1
wait "$debian" || status=1
for name in alpine debian; do
  echo
  echo "== $name"
  cat "$logs/$name"
done

echo
if [ "$status" -eq 0 ]; then echo "All scenarios passed."; else echo "Some scenarios FAILED."; fi
exit "$status"
