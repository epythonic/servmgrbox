# Какой программой Compose управляются проекты этой среды контейнеров.
#
#   docker|podman   среда, контейнеры которой показаны
#
# Печатает plugin (`docker compose`), standalone (`docker-compose`) или podman
# (`podman-compose`); пусто — подходящей программы нет. Программа другой среды
# не годится: её действия пошли бы мимо показанных контейнеров. Ничего не
# меняет. Скрипт рассчитан на POSIX sh.
has() { command -v "$1" >/dev/null 2>&1; }
# Под именем docker бывает Podman (пакет podman-docker).
if [ "$1" = podman ] || docker --version 2>/dev/null | grep -qi podman; then
  if has podman-compose; then echo podman; exit 0; fi
  [ "$1" != podman ] || exit 0
fi
if docker compose version >/dev/null 2>&1; then echo plugin
elif has docker-compose; then echo standalone
fi
exit 0
