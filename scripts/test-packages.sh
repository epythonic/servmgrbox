#!/usr/bin/env bash
# Запускает сценарии скриптов пакетов из src-tauri/src/scripts/ в одноразовых
# контейнерах с настоящими APT и apk. Это те же файлы, которые приложение
# отправляет на сервер. Пакеты берутся из местных репозиториев, которые
# собирают scripts/packages/make-*-repo.sh.
#
#   ./scripts/test-packages.sh
#
# Нужен Docker. Первый запуск собирает образы, поэтому один раз нужна сеть.
# Контейнеры работают без сети и без доступа к файлам этого компьютера, кроме
# самих скриптов (только чтение), и удаляются после прогона.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
logs="$(mktemp -d)"
trap 'rm -r "$logs"' EXIT
# Номер в имени образа растёт, когда меняются репозитории или этот список.
version=4

# build NAME BASE MANAGER: собрать образ, если его ещё нет
build() {
  local image="servmgrbox-test-packages-$1:$version" install
  docker image inspect "$image" >/dev/null 2>&1 && return
  echo "Building $image (once)..."
  if [ "$3" = apt ]; then
    install="apt-get update && apt-get install -y --no-install-recommends openssh-server sudo && sh /tmp/make-repo.sh"
  else
    install="apk add --no-cache openssh sudo abuild && sh /tmp/make-repo.sh"
  fi
  docker build -q -t "$image" -f - "$root/scripts/packages" >/dev/null <<DOCKERFILE
FROM $2
COPY make-$3-repo.sh /tmp/make-repo.sh
RUN $install && rm /tmp/make-repo.sh
DOCKERFILE
}

# run NAME MANAGER: сценарии менеджера на одном образе
run() {
  local disks=()
  # Файл блокировки APT на своём временном диске получает малый номер: сценарий
  # чужого замка находит файл с таким же номером сразу. На диске системы номера
  # доходят до миллионов, и подбор не укладывался в отведённое время.
  [ "$2" = apt ] && disks=(--tmpfs /var/cache/apt/archives:mode=755)
  docker run --rm --network none ${disks[@]+"${disks[@]}"} \
    -v "$root/src-tauri/src/scripts:/scripts:ro" \
    -v "$root/scripts/packages:/scenarios:ro" \
    "servmgrbox-test-packages-$1:$version" sh "/scenarios/$2-scenarios.sh" >"$logs/$1" 2>&1
}

systems=(
  "debian12 debian:12 apt"
  "debian13 debian:13 apt"
  "ubuntu2404 ubuntu:24.04 apt"
  "alpine320 alpine:3.20 apk"
  "alpine alpine:3 apk"
)

# Образы и прогоны независимы, поэтому идут одновременно.
jobs=()
for system in "${systems[@]}"; do
  read -r name base manager <<<"$system"
  { build "$name" "$base" "$manager" && run "$name" "$manager"; } & jobs+=("$!")
done
status=0
for job in "${jobs[@]}"; do wait "$job" || status=1; done
for system in "${systems[@]}"; do
  read -r name _ <<<"$system"
  echo
  echo "== $name"
  cat "$logs/$name" 2>/dev/null || echo "  FAIL  the image was not built"
done

echo
if [ "$status" -eq 0 ]; then echo "All scenarios passed."; else echo "Some scenarios FAILED."; fi
exit "$status"
