# Завершает процесс и говорит, чем это кончилось. Сигнал уходит не больше одного
# раза и только тому процессу, который назван.
#
#   PID START SIGNAL ACCEPTED
#
# START — время запуска в тиках: номер мог перейти к другому процессу. SIGNAL —
# TERM или KILL. ACCEPTED «yes» — согласие потерять связь, если подключение идёт
# через этот процесс.
#
# Права показывает `kill -0`, который ничего не меняет. Текст ошибок не
# разбирается: он зависит от языка сервера.
#
# Коды выхода. Сигнал отправлен:
#   0   процесс завершён
#   46  процесс ещё работает через три секунды
#   47  процесс завершён, но родитель ещё не убрал его запись (зомби)
# Сигнал не отправлен:
#   43  такого процесса уже нет или его номер занял другой
#   44  процесс чужой, нужен root
#   48  это PID 1
#   49  это поток ядра
#   50  через процесс идёт подключение, а согласия нет
#   51  процесс уже завершён и был зомби
#   остальное — ошибка kill (причина в stderr)
#
# Рассчитан на POSIX sh, BusyBox и GNU.
pid=$1
start=$2

# look: состояние процесса, флаги и время запуска; пусто, если его нет. Поля
# считаются от последней скобки: имя процесса бывает любым.
look() { awk '{ line = line "\n" $0 } END { sub(/.*\) /, "", line); split(line, f, " "); print f[1], f[7], f[20] }' "/proc/$pid/stat" 2>/dev/null; }
# read_now: разобрать ответ look по переменным
read_now() {
  now=$(look)
  state=${now%% *}
  started=${now##* }
  flags=${now#* }
  flags=${flags%% *}
}

[ "$pid" != 1 ] || exit 48
read_now
[ -n "$now" ] && [ "$started" = "$start" ] || exit 43
# PF_KTHREAD, 0x00200000: такие процессы сигналов не слушают.
[ $((flags / 2097152 % 2)) = 0 ] || exit 49
case $state in Z | X) exit 51 ;; esac

if [ "$4" != yes ]; then
  above=$$
  steps=0
  while [ "${above:-0}" -gt 1 ] 2>/dev/null && [ "$steps" -lt 64 ]; do
    [ "$above" != "$pid" ] || exit 50
    steps=$((steps + 1))
    above=$(awk '/^PPid:/ { print $2; exit }' "/proc/$above/status" 2>/dev/null)
  done
fi

kill -0 "$pid" 2>/dev/null || exit 44
kill "-$3" "$pid" || exit 1

tries=0
while :; do
  read_now
  [ -n "$now" ] && [ "$started" = "$start" ] || exit 0
  case $state in Z | X) zombie=yes ;; *) zombie=no ;; esac
  # Зомби живёт миг, если родитель на месте: ему даётся то же время.
  [ "$tries" -lt 15 ] || break
  tries=$((tries + 1))
  sleep 0.2 2>/dev/null || { sleep 1; tries=$((tries + 4)); }
done
[ "$zombie" = no ] || exit 47
exit 46
