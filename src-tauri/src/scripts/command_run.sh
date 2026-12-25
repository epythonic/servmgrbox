# Выполняет сохранённую команду пользователя и сообщает, чем она закончилась.
#
# Метка запуска лежит в переменной `mark`, текст команды — в `work`: их вместе с
# этим скриптом читает из stdin загрузчик (`saved_commands.rs`). В аргументах
# метки нет, иначе её напечатал бы `ps`. Остаток stdin — связь с приложением:
# слово `stop` останавливает команду.
#
# stdout: вывод команды вместе с её ошибками, а после её конца строки с меткой:
#   exit КОД        команда закончилась
#   background N    после неё работают ещё N процессов
#   stopped         остановлена по просьбе, процессов не осталось
#   remains         остановлена по просьбе, но часть процессов работает
#   nosetsid        команда не запускалась: остановить её было бы нечем
#   end             слов больше не будет
# stderr: `метка alive` перед запуском и раз в 15 секунд — связь жива, даже если
# команда молчит.
#
# Конец stdin без слова `stop` значит, что приложения больше нет. Команда тогда
# работает дальше: оборвать её на середине хуже.

# Печатает слово для приложения.
say() { printf '%s %s\n' "$mark" "$1"; }

if ! command -v setsid >/dev/null 2>&1; then
  say nosetsid
  say end
  exit 0
fi

# Оболочка входа. У root вход бывает закрыт, и её место занимает программа,
# которая только отказывает.
shell=${SHELL:-/bin/sh}
case $shell in */nologin | */false) shell=/bin/sh ;; esac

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
  # Просьба могла прийти раньше, чем команда получила свою группу: сигнал ушёл
  # бы в пустоту, а команда осталась бы работать.
  while [ "$(left)" = 0 ] && kill -s 0 "$job" 2>/dev/null; do
    sleep 0.1 2>/dev/null || sleep 1
  done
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

# Напоминает приложению, что связь жива. Без команды напоминать не о чем: иначе
# эта функция пережила бы обёртку, которую команда сняла сама.
remind() {
  while sleep 15 2>/dev/null && kill -s 0 "$job" 2>/dev/null; do
    printf '%s alive\n' "$mark" >&2
  done
}

printf '%s alive\n' "$mark" >&2
exec 3<&0 </dev/null
{
  # Команда — часть конвейера, а не фоновый процесс: фоновому оболочка велит не
  # замечать SIGINT и SIGQUIT, и вернуть их ему уже нечем. По конвейеру идут
  # номер её группы и код, а вывод — мимо него, через дескриптор 5.
  {
    # shellcheck disable=SC2016
    sh -c 'echo "job $$"; exec setsid "$1" -c "$2" >&5 2>&1 3<&- 5>&-' sh "$shell" "$work"
    echo "code $?"
  } 2>/dev/null | {
    exec 5>&-
    read -r word job
    [ "$word" = job ] || exit 0
    guard 2>/dev/null &
    guard=$!
    remind >/dev/null 3<&- &
    remind=$!
    # Без кода исход неизвестен: команда сняла того, кто его передаёт.
    read -r word code
    kill -s TERM "$guard" 2>/dev/null
    wait "$guard" 2>/dev/null
    kill -s TERM "$remind" 2>/dev/null
    [ -z "$code" ] || say "exit $code"
    background=$(left)
    [ "$background" = 0 ] || say "background $background"
    say end
  }
  # Посредник ниже: если связь потеряна, команда должна печатать в пустоту, а не
  # умереть на первой же строке.
} 5>&1 | {
  trap '' PIPE
  exec 3<&-
  cat
  cat >/dev/null
}
