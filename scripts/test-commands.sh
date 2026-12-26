#!/usr/bin/env bash
# Запускает сценарии скрипта, который выполняет сохранённые команды, в
# одноразовых контейнерах Alpine и Debian. Это тот же файл из
# src-tauri/src/scripts/, который приложение отправляет на сервер.
#
#   ./scripts/test-commands.sh
#
# Нужен Docker. Контейнеры работают без сети и без доступа к файлам этого
# компьютера, кроме самих скриптов (только чтение), и удаляются после прогона.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
logs="$(mktemp -d)"
trap 'rm -r "$logs"' EXIT

# run IMAGE LOG: сценарии на одном образе
run() {
  docker run --rm --init --network none \
    -v "$root/src-tauri/src/scripts:/scripts:ro" \
    -v "$root/scripts/commands/run-scenarios.sh:/scenarios.sh:ro" \
    "$1" sh /scenarios.sh >"$2" 2>&1
}

# Запуски независимы, поэтому идут одновременно.
status=0
pids=
run alpine:3 "$logs/alpine" & pids="$pids $!"
run debian:stable-slim "$logs/debian" & pids="$pids $!"
for pid in $pids; do wait "$pid" || status=1; done
for name in alpine debian; do
  echo
  echo "== $name"
  cat "$logs/$name"
done

echo
if [ "$status" -eq 0 ]; then echo "All scenarios passed."; else echo "Some scenarios FAILED."; fi
exit "$status"
