# Обходит папку и всё внутри неё на той же файловой системе и называет самое
# большое: папки и файлы, занятое ими место. Ничего не меняет. Рассчитан на POSIX
# sh, BusyBox и GNU. Идёт от root, если сервер это позволяет.
#
# Скрипт, метку и папку приложение передаёт через ввод (over_stdin в
# script_output.rs), и ввод остаётся открытым. Любое слово в нём или его конец —
# отмена либо потеря связи — останавливает обход.
#
#   mark     метка частей ответа
#   work     строки: папка; она же в необычном написании (`/.` и `//.` вперемешку
#            на конце); наименьший размер в килобайтах; срок в секундах
#
# du повторяет написание папки в каждой строке. Имя файла может содержать перевод
# строки, а за ним что угодно, но угадать написание, выбранное при запуске, не
# может: строка без него — продолжение имени, а не запись.
#
# Части:
#
#   nofolder  папки нет, или войти в неё нельзя; других частей, кроме end, нет
#   place     папка источника, подключённая здесь, и вид файловой системы; пусто,
#             если папка — не место подключения
#   walk      код du; сколько записей обойдено; сколько папок не прочитано. Код
#             больше единицы — обход прерван
#   entries   килобайт, «whole» или «broken», путь — от больших к меньшим, не
#             больше `most`. У «broken» путь оборван на переводе строки
#   facts     время изменения, длина, вид, путь — для записей из entries
#   used      килобайт занято на файловой системе
#   end
part() { printf '\n%s %s\n' "$mark" "$1"; }
# Сколько записей отдавать.
most=5000
export LC_ALL=C

{
  IFS= read -r folder
  IFS= read -r spelled
  read -r floor
  read -r limit
} <<EOF
$work
EOF
exec 3<&0

if ! cd "$folder/" 2>/dev/null; then part nofolder; part end; exit 0; fi
folder=$(pwd -P)
cd /
export folder spelled

# Пишет путь так, как ядро пишет его в mountinfo.
coded='
  function coded(path) {
    gsub(/\\/, "\\134", path); gsub(/ /, "\\040", path); gsub(/\t/, "\\011", path)
    return path
  }'

part place
awk "$coded"'
  BEGIN { folder = coded(ENVIRON["folder"]) }
  $5 == folder { for (i = 7; i < NF; i++) if ($i == "-") break; found = $4 "\t" $(i+1) }
  END { if (found != "") print found }' /proc/self/mountinfo 2>/dev/null

# Та же файловая система бывает подключена ещё раз внутри папки. GNU du посчитал
# бы её дважды; du из BusyBox повторы узнаёт сам и такого ключа не имеет. Место
# пропускается, только если то же содержимое обход встретит по другому пути:
# папку подключают и саму на себя, и снаружи, и тогда другого пути нет.
set --
if du --exclude=x -s /dev/null >/dev/null 2>&1; then
  while IFS= read -r again; do
    [ -n "$again" ] || continue
    again=$(printf "$(printf '%s' "$again" | sed 's/%/%%/g')x"); again=${again%x}
    set -- "$@" "--exclude=$(printf '%s' "$spelled/$again" | sed 's/[][*?\\]/\\&/g')"
  done <<EOF
$(awk "$coded"'
  # Лежит ли путь в папке или совпадает с ней.
  function within(path, home) { return home == "/" || path == home || index(path, home "/") == 1 }
  # Путь внутри одной папки, перенесённый в другую.
  function moved(path, from, to) {
    path = from == "/" ? path : substr(path, length(from) + 1)
    if (path == "/") path = ""
    return to == "/" ? (path == "" ? "/" : path) : to path
  }
  # Место подключения, которому принадлежит путь.
  function cover(path,   place, best) {
    best = ""
    for (place in device) if (within(path, place) && length(place) > length(best)) best = place
    return best
  }
  { if (!($5 in device)) order[++count] = $5; device[$5] = $3; source[$5] = $4 }
  END {
    folder = coded(ENVIRON["folder"]); home = cover(folder)
    # Папка в самой файловой системе, а не в дереве сервера.
    inner = moved(folder, home, source[home])
    for (i = 1; i <= count; i++) {
      place = order[i]; from = source[place]
      if (device[place] != device[home] || place == folder || !within(place, folder)) continue
      twice = 0
      if (within(from, inner)) {
        other = moved(from, inner, folder); above = cover(other)
        twice = other != place && device[above] == device[home] && moved(other, above, source[above]) == from
      }
      for (kept in taken) if (within(from, kept)) twice = 1
      if (twice) print substr(place, folder == "/" ? 2 : length(folder) + 2)
      else if (!within(from, inner)) taken[from] = 1
    }
  }' /proc/self/mountinfo 2>/dev/null)
EOF
fi

# Обход уступает место остальной работе сервера.
low=
if nice -n 19 true 2>/dev/null; then low='nice -n 19'; fi
if ionice -c 3 true 2>/dev/null; then low="$low ionice -c 3"; fi
if timeout 1 true 2>/dev/null; then low="$low timeout $limit"; fi

# Обход и слежение за вводом. Последней строкой печатает код du.
walk() {
  # shellcheck disable=SC2086
  $low du -axk "$@" "$spelled" 3<&- 4>&- &
  walker=$!
  { read -r word <&3; kill "$walker"; } >/dev/null 2>&1 4>&- &
  watch=$!
  wait "$walker"
  code=$?
  kill "$watch" 2>/dev/null
  printf '\n%s code %s\n' "$mark" "$code"
}

# Жалобы du идут отдельно от записей: иначе они разрезали бы строки посередине.
# Файл, исчезнувший во время обхода, непрочитанной папкой не считается.
# Запись печатается, когда пришла следующая: только тогда ясно, что имя кончилось.
# Если обход прерван, последняя строка может быть обрезана, и её здесь нет.
# Размер печатается как есть: большое число awk записал бы как 2.1e+09.
found=$(
  {
    walk "$@" 2>&1 >&4 | awk -v word="$mark" '/^du: / && !/No such file or directory$/ { count++ } END { printf "\n%s unread %d\n", word, count }' >&4
  } 4>&1 | awk -v floor="$floor" -v word="$mark" '
    BEGIN { spelled = ENVIRON["spelled"] }
    # Отдаёт запись, которая ждала своего конца. Сама папка нужна и маленькой.
    function release() {
      if (held && (size + 0 >= floor + 0 || path == spelled)) print size "\t" (broken ? "broken" : "whole") "\t" path
      held = 0
    }
    index($0, word " code ") == 1 {
      code = substr($0, length(word) + 7)
      if (code + 0 > 1) held = 0
      release()
      next
    }
    index($0, word " unread ") == 1 { unread = substr($0, length(word) + 9); next }
    # Пустая строка бывает и концом имени, и строкой перед меткой.
    $0 == "" { blank = 1; next }
    {
      if (blank) broken = 1
      blank = 0
      tab = index($0, "\t")
      name = substr($0, tab + 1)
      if (tab > 1 && index(name, spelled) == 1 && substr($0, 1, tab - 1) ~ /^[0-9]+$/) {
        release()
        size = substr($0, 1, tab - 1); path = name; broken = 0; held = 1; count++
      } else broken = 1
    }
    # Сортировка поставит итог первым.
    END { release(); printf "999999999999999\twalk\t%s %d %d\n", code, count, unread }
  ' | sort -rn | head -n $((most + 1))
)

part walk
printf '%s\n' "$found" | awk -F '\t' '$2 == "walk" { print $3 }'
part entries
printf '%s\n' "$found" | awk -F '\t' '$2 != "walk"'
part facts
printf '%s\n' "$found" | awk -F '\t' '$2 == "whole"' | cut -f 3- | tr '\n' '\0' |
  xargs -0 stat -c '%Y|%s|%F|%n' 2>/dev/null
part used
df -Pk "$folder" 2>/dev/null | awk '
  NR > 1 && !found {
    for (i = 5; i <= NF; i++)
      if ($i ~ /^([0-9]+%|-)$/ && $(i-2) ~ /^[0-9]+$/) { print $(i-2); found = 1; break }
  }'
