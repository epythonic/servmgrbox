# Контейнеры, образы, тома или сети Docker либо Podman строками JSON.
#
#   PROGRAM MARK SECTION LIMIT ROOM [ONLY]
#
# SECTION — containers, labeled, compose, images, volumes или networks; labeled —
# это контейнеры вместе с их метками, compose — контейнеры проектов Compose, в их
# состоянии есть метки, образ и время создания. LIMIT — сколько записей
# напечатать не больше. ROOM — сколько байт отдать состояниям: вывод длиннее
# своего предела приложение отбросило бы целиком. ONLY — имя или полный
# идентификатор одного контейнера.
# MARK — случайное слово из букв и цифр: им начинаются строки, которые делят
# вывод на части, и текст программы подделать их не может.
#
#   MARK items    записи списка
#   MARK states   для контейнеров: состояние каждого из `container inspect`
#   MARK cut      состояния не поместились, и часть контейнеров пропущена
#   MARK now      для контейнеров: время сервера, секунды Unix
#   MARK unused   для томов: имена тех, которыми не пользуется ни один контейнер;
#                 части нет, если программа на этот вопрос не ответила
#   MARK end
#
# Поля спрашиваются поимённо. На `{{json .}}` Podman отвечает в каждой версии
# по-своему, а Docker считает размер каждого контейнера на диске.
#
# Коды выхода: 64 неверные аргументы, остальное — код программы, причина в
# stderr. Ничего не меняет. Скрипт рассчитан на POSIX sh.
runtime=$1
mark=$2
section=$3
limit=$4
room=$5
only=${6-}
case "$mark" in ''|*[!A-Za-z0-9]*) echo 'Invalid mark' >&2; exit 64 ;; esac
case "$limit" in ''|*[!0-9]*) echo 'Invalid limit' >&2; exit 64 ;; esac
case "$room" in ''|*[!0-9]*) echo 'Invalid room' >&2; exit 64 ;; esac
case "$only" in *[!A-Za-z0-9_.-]*) echo 'Invalid container name' >&2; exit 64 ;; esac

# inspect_states ID...: состояние каждого контейнера строкой JSON
inspect_states() {
  "$runtime" container inspect --format '{"ID":{{json .ID}},"State":{{json .State}},"Restart":{{json .HostConfig.RestartPolicy.Name}},"AutoRemove":{{json .HostConfig.AutoRemove}},"Project":{{json (index .Config.Labels "com.docker.compose.project")}}'"$more"'}' "$@"
}

more=
filter=
case "$section" in
  containers|labeled|compose)
    if [ "$section" = labeled ]; then
      more=',"Labels":{{json .Config.Labels}}'
      section=containers
    elif [ "$section" = compose ]; then
      more=',"Labels":{{json .Config.Labels}},"Image":{{json .Image}},"ImageName":{{json .Config.Image}},"Created":{{json .Created}}'
      filter='--filter label=com.docker.compose.project'
      section=containers
    fi
    # shellcheck disable=SC2086 # фильтр — два слова или ни одного
    items=$("$runtime" ps -a --no-trunc $filter --format '{"ID":{{json .ID}},"Names":{{json .Names}},"Image":{{json .Image}},"Ports":{{json .Ports}}}') || exit $?
    if [ -n "$only" ]; then
      items=$(printf '%s\n' "$items" | grep -F -e "\"ID\":\"$only\"" -e "\"Names\":\"$only\"")
    fi
    ;;
  images)
    items=$("$runtime" image ls --format '{"ID":{{json .ID}},"Repository":{{json .Repository}},"Tag":{{json .Tag}},"Size":{{json .Size}},"CreatedAt":{{json .CreatedAt}}}') || exit $?
    ;;
  volumes)
    items=$("$runtime" volume ls --format '{"Name":{{json .Name}},"Driver":{{json .Driver}},"Mountpoint":{{json .Mountpoint}}}') || exit $?
    ;;
  networks)
    # У сетей Podman нет области, а у Podman 3 и драйвера.
    items=$("$runtime" network ls --format '{"ID":{{json .ID}},"Name":{{json .Name}},"Driver":{{json .Driver}},"Scope":{{json .Scope}}}' 2>/dev/null) ||
      items=$("$runtime" network ls --format '{"ID":{{json .ID}},"Name":{{json .Name}},"Driver":{{json .Driver}}}' 2>/dev/null) ||
      items=$("$runtime" network ls --format '{"ID":{{json .ID}},"Name":{{json .Name}}}') || exit $?
    ;;
  *) echo 'Unknown container resource section' >&2; exit 64 ;;
esac
items=$(printf '%s\n' "$items" | sed -n "1,${limit}p")

if [ "$section" = containers ]; then
  # В идентификаторах только шестнадцатеричные цифры, поэтому без кавычек они
  # безопасно расходятся на отдельные аргументы.
  ids=$(printf '%s\n' "$items" | sed -n 's/^{"ID":"\([0-9a-f]*\)".*/\1/p')
  states=
  if [ -n "$ids" ]; then
    # `.ID`, а не `.Id`: второго имени Podman не знает.
    states=$(inspect_states $ids 2>/dev/null) || {
      # Контейнер мог исчезнуть после чтения списка: остальных это не касается,
      # их состояния напечатаны. Любая другая ошибка — сбой чтения, и пустым
      # списком он выглядеть не должен.
      present=$("$runtime" ps -aq --no-trunc) || exit $?
      for id in $ids; do
        case "$states" in *"\"ID\":\"$id\""*) continue ;; esac
        case "$present" in *"$id"*) inspect_states "$id" >/dev/null || exit $? ;; esac
      done
    }
  fi
fi

printf '%s items\n%s\n' "$mark" "$items"
if [ "$section" = containers ]; then
  printf '%s states\n' "$mark"
  printf '%s\n' "$states" | LC_ALL=C awk -v room="$room" -v mark="$mark" '
    { room -= length($0) + 1 }
    room < 0 { print mark " cut"; exit }
    { print }'
  printf '%s now\n' "$mark"
  date +%s
elif [ "$section" = volumes ]; then
  if unused=$("$runtime" volume ls -q --filter dangling=true 2>/dev/null); then
    printf '%s unused\n%s\n' "$mark" "$unused"
  fi
fi
printf '%s end\n' "$mark"
