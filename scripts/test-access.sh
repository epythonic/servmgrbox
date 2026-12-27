#!/usr/bin/env bash
# Запускает сценарии скриптов, которые выясняют права до действия или только
# читают, в одноразовых контейнерах Alpine и Debian. Это те же файлы из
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

# run IMAGE SCENARIOS LOG: один файл сценариев на одном образе
run() {
  # Подключать файловые системы нужно только сценариям диска.
  local rights=()
  if [ "$2" = disk ]; then rights=(--cap-add SYS_ADMIN --security-opt apparmor=unconfined); fi
  docker run --rm --init --network none --tmpfs /small:size=64k,mode=1777 ${rights[@]+"${rights[@]}"} \
    -v "$root/src-tauri/src/scripts:/scripts:ro" \
    -v "$root/scripts/access/$2-scenarios.sh:/scenarios.sh:ro" \
    "$1" sh /scenarios.sh >"$3" 2>&1
}

# Запуски независимы, поэтому идут одновременно.
status=0
pids=
for scenarios in access reading keys sockets tunnels processes disk power outdated logs problems sites; do
  run alpine:3 $scenarios "$logs/$scenarios-alpine" & pids="$pids $!"
  run debian:stable-slim $scenarios "$logs/$scenarios-debian" & pids="$pids $!"
done
for pid in $pids; do wait "$pid" || status=1; done
for name in access-alpine access-debian reading-alpine reading-debian keys-alpine keys-debian sockets-alpine sockets-debian tunnels-alpine tunnels-debian processes-alpine processes-debian disk-alpine disk-debian power-alpine power-debian outdated-alpine outdated-debian logs-alpine logs-debian problems-alpine problems-debian sites-alpine sites-debian; do
  echo
  echo "== $name"
  cat "$logs/$name"
done

echo
if [ "$status" -eq 0 ]; then echo "All scenarios passed."; else echo "Some scenarios FAILED."; fi
exit "$status"
