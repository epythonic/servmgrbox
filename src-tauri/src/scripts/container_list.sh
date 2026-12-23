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
  containers) list='ps -a' ;;
  images) list='image ls' ;;
  volumes) list='volume ls' ;;
  networks) list='network ls' ;;
  *) printf 'Unknown container resource section\n' >&2; exit 64 ;;
esac

is_podman=
format='{{json .}}'
stats_format=$format
# Podman отвечает на `{{json .}}` иначе, чем Docker, и в каждой версии по-своему,
# поэтому нужные поля запрашиваются по одному в записи Docker. Команда `docker`
# тоже может оказаться Podman: ссылкой на него, и тогда он называет себя
# «docker version», а настоящий Docker — «Docker version». Docker так не спрашивают: в старых версиях
# некоторых полей ещё нет.
case $("$runtime" --version 2>/dev/null) in
  podman*|'docker version'*)
    is_podman=1
    case "$section" in
      # .State у Podman 4 — это «Up 2 seconds ago», а не состояние.
      containers) format='{"ID":{{json .ID}},"Names":{{json .Names}},"Image":{{json .Image}},"State":{{json .ListContainer.State}},"Status":{{json .Status}},"Ports":{{json .Ports}}}' ;;
      images) format='{"ID":{{json .ID}},"Repository":{{json .Repository}},"Tag":{{json .Tag}},"Size":{{json .Size}},"CreatedSince":{{json .CreatedSince}}}' ;;
      volumes) format='{"Name":{{json .Name}},"Driver":{{json .Driver}}}' ;;
      networks)
        format='{"ID":{{json .ID}},"Name":{{json .Name}},"Driver":{{json .Driver}}}'
        # Podman 3 не сообщает драйвер сети.
        "$runtime" network ls --format "$format" >/dev/null 2>&1 || format='{"ID":{{json .ID}},"Name":{{json .Name}}}'
        ;;
    esac
    stats_format='{"ID":{{json .ID}},"Name":{{json .Name}},"CPUPerc":{{json .CPUPerc}},"MemUsage":{{json .MemUsage}},"MemPerc":{{json .MemPerc}},"NetIO":{{json .NetIO}},"BlockIO":{{json .BlockIO}}}'
    ;;
esac

# $list без кавычек: это подкоманда из двух слов, заданная выше.
items=$("$runtime" $list --format "$format") || exit $?
items=$(printf '%s\n' "$items" | sed -n "${start},${end}p")

printf '__SERVMGRBOX_DOCKER_ITEMS_V1__\n%s\n' "$items"
printf '__SERVMGRBOX_DOCKER_STATS_V1__\n'
if [ "$section" = containers ] && [ -n "$items" ]; then
  ids=$(printf '%s\n' "$items" | sed -n 's/.*"ID"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | sed -n '/^[[:alnum:]_.:-][[:alnum:]_.:-]*$/p' | sed -n "1,${limit}p")
  # Podman отказывается считать нагрузку, если среди названных есть хоть один
  # остановленный контейнер. Без имён он сам берёт все работающие; лишние
  # отбросит приложение.
  if [ -n "$is_podman" ]; then
    "$runtime" stats --no-stream --format "$stats_format" 2>/dev/null || true
  elif [ -n "$ids" ]; then
    # Идентификаторы отобраны выше по допустимым знакам, поэтому без кавычек они
    # безопасно расходятся на отдельные аргументы.
    "$runtime" stats --no-stream --format "$stats_format" $ids 2>/dev/null || true
  fi
fi
