# Страница ресурсов Docker или Podman в виде строк JSON.
#
#   PROGRAM SECTION OFFSET LIMIT
#
# SECTION — containers, images, volumes или networks. Печатает на одну запись
# больше LIMIT: по ней видно, что есть продолжение. Для контейнеров вторым
# блоком идёт нагрузка. Коды выхода: 64 неверные аргументы, остальное — код
# программы. Ничего не меняет. Скрипт рассчитан на POSIX sh.
runtime=$1
section=$2
offset=$3
limit=$4
case "$offset:$limit" in *[!0-9:]*|:*) printf 'Invalid page bounds\n' >&2; exit 64 ;; esac
start=$((offset + 1))
end=$((offset + limit + 1))

case "$section" in
  containers)
    "$runtime" ps -a --format '{{json .}}' >/dev/null || exit $?
    items=$("$runtime" ps -a --format '{{json .}}' | sed -n "${start},${end}p")
    ;;
  images)
    "$runtime" image ls --format '{{json .}}' >/dev/null || exit $?
    items=$("$runtime" image ls --format '{{json .}}' | sed -n "${start},${end}p")
    ;;
  volumes)
    "$runtime" volume ls --format '{{json .}}' >/dev/null || exit $?
    items=$("$runtime" volume ls --format '{{json .}}' | sed -n "${start},${end}p")
    ;;
  networks)
    "$runtime" network ls --format '{{json .}}' >/dev/null || exit $?
    items=$("$runtime" network ls --format '{{json .}}' | sed -n "${start},${end}p")
    ;;
  *) printf 'Unknown container resource section\n' >&2; exit 64 ;;
esac

printf '__SERVMGRBOX_DOCKER_ITEMS_V1__\n%s\n' "$items"
printf '__SERVMGRBOX_DOCKER_STATS_V1__\n'
if [ "$section" = containers ] && [ -n "$items" ]; then
  ids=$(printf '%s\n' "$items" | sed -n 's/.*"ID"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | sed -n '/^[[:alnum:]_.:-][[:alnum:]_.:-]*$/p' | sed -n "1,${limit}p")
  if [ -n "$ids" ]; then
    # Identifiers are allowlisted above, so intentional field splitting passes
    # the page as individual runtime arguments without evaluating shell syntax.
    "$runtime" stats --no-stream --format '{{json .}}' $ids 2>/dev/null || true
  fi
fi
