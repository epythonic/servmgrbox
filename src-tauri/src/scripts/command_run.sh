# Выполняет сохранённую команду пользователя и сообщает, чем она закончилась.
#
# Аргумент: метка запуска. Текст команды лежит в переменной `work`: его вместе с
# этим скриптом читает из stdin загрузчик (`saved_commands.rs`). Остаток stdin —
# связь с приложением: слово `stop` останавливает команду.
#
# stdout: вывод команды вместе с её ошибками, а после её конца строки с меткой:
#   exit КОД        команда закончилась
#   background N    после неё работают ещё N процессов
#   stopped         остановлена по просьбе, процессов не осталось
#   remains         остановлена по просьбе, но часть процессов работает
#   nosetsid        команда не запускалась: остановить её было бы нечем
#   end             слов больше не будет
# stderr: `метка alive` при запуске и раз в 15 секунд — связь жива, даже если
# команда молчит.
#
# Конец stdin без слова `stop` значит, что приложения больше нет. Команда тогда
# работает дальше: оборвать её на середине хуже.
mark=$1

# Печатает слово для приложения.
say() { printf '%s %s\n' "$mark" "$1"; }

if ! command -v setsid >/dev/null 2>&1; then
  say nosetsid
  say end
  exit 0
fi

# Считает живые процессы группы команды.
left() {
  count=0
  for stat in /proc/[0-9]*/stat; do
    { read -r line < "$stat"; } 2>/dev/null || continue
    # Имя программы стоит в скобках и может содержать пробелы.
    # shellcheck disable=SC2086
    set -- ${line##*) }
    if [ "$3" = "$job" ] && [ "$1" != Z ]; then count=$((count + 1)); fi
  done
  echo "$count"
}

# Ждёт слова `stop` и снимает группу: сначала просьбой, через три секунды силой.
guard() {
  read -r word <&3 || exit 0
  [ "$word" = stop ] || exit 0
  # Дальше прерывать нельзя: приложение ждёт ответа.
  trap '' TERM
  kill -s TERM -- "-$job" 2>/dev/null
  tries=0
  while [ "$tries" -lt 15 ] && [ "$(left)" != 0 ]; do
    sleep 0.2 2>/dev/null || sleep 1
    tries=$((tries + 1))
  done
  if [ "$(left)" != 0 ]; then
    kill -s KILL -- "-$job" 2>/dev/null
    sleep 1
  fi
  if [ "$(left)" = 0 ]; then say stopped; else say remains; fi
}

# Напоминает приложению, что связь жива.
remind() {
  while :; do
    printf '%s alive\n' "$mark" >&2
    # Иначе этот `sleep` держал бы канал открытым после конца команды.
    sleep 15 2>/dev/null
  done
}

exec 3<&0 </dev/null
{
  setsid "${SHELL:-/bin/sh}" -c "$work" 2>&1 3<&- &
  job=$!
  guard 2>/dev/null &
  guard=$!
  remind >/dev/null 3<&- &
  remind=$!
  wait "$job"
  code=$?
  kill -s TERM "$guard" 2>/dev/null
  wait "$guard" 2>/dev/null
  kill -s TERM "$remind" 2>/dev/null
  say "exit $code"
  background=$(left)
  [ "$background" = 0 ] || say "background $background"
  say end
  # Посредник ниже: если связь потеряна, команда должна печатать в пустоту, а не
  # умереть на первой же строке.
} | {
  trap '' PIPE
  exec 3<&-
  cat
  cat >/dev/null
}
