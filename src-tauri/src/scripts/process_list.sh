# Все процессы сервера из /proc. Ничего не меняет, root не нужен, программа ps —
# тоже. Рассчитан на POSIX sh, BusyBox и GNU.
#
# Приложение ставит перед скриптом строку `mark=…` — метку строк, делящих вывод
# на части (script_output.rs). В аргументах её нет: их видит любой процесс
# сервера, а скрипт печатает чужие командные строки.
#
#   TWICE    «yes»: прочитать счётчики дважды с паузой в полсекунды
#
# Части:
#
#   earlier   если просили дважды: как counters, но до паузы
#   counters  время работы сервера; затем на каждый процесс: номер, состояние,
#             родитель, флаги, тики процессора в программе и в ядре, потоки,
#             время запуска в тиках
#   status    номер, uid, память в КБ или «-», имя
#   clock     тиков в секунде, ядер, памяти в КБ; чего нет, вместо того «-»
#   view      uid того, кто читает, и «yes», если ему видны чужие процессы
#   path      номера процессов, через которые идёт это подключение
#   users     uid и имя
#   commands  начало командной строки каждого процесса под строкой
#             «==> /proc/НОМЕР/cmdline <==»; слова разделены нулевым байтом
#
# Процесс, который закончился посреди чтения, есть не во всех частях.
# Код выхода 0; 1 — /proc не читается.
twice=$1
part() { printf '%s %s\n' "$mark" "$1"; }

# Сколько байт командной строки отдавать.
command_bytes=512

[ -r /proc/self/stat ] || { echo "/proc is not readable" >&2; exit 1; }

# Имя в скобках бывает любым, даже с переводом строки, поэтому поля считаются от
# последней скобки. Запись целая, когда после неё есть все нужные поля: в имя
# (15 байт) столько не поместится, и выдать его начало за запись нельзя. Иначе
# процесс спрятался бы из списка и показал вместо себя чужой номер.
counters() {
  read -r uptime rest < /proc/uptime
  echo "$uptime"
  cat /proc/[0-9]*/stat 2>/dev/null | awk '
    {
      line = held == "" ? $0 : held "\n" $0
      tail = line
      sub(/.*\) /, "", tail)
      if (split(tail, f, " ") < 20) { held = line; next }
      held = ""
      pid = line
      sub(/ .*/, "", pid)
      # Сумму больших чисел awk напечатал бы как 2.1e+09: складывает приложение.
      print pid, f[1], f[2], f[7], f[12], f[13], f[18], f[20]
    }'
}

if [ "$twice" = yes ]; then
  part earlier
  counters
  sleep 0.5 2>/dev/null || sleep 1
fi
part counters
counters

status=$(cat /proc/[0-9]*/status 2>/dev/null | awk '
  function show() { if (pid != "") print pid, uid, memory, name }
  /^Name:/ { show(); name = substr($0, 7); pid = ""; memory = "-"; next }
  /^Pid:/ { pid = $2; next }
  /^Uid:/ { uid = $3; next }
  /^VmRSS:/ { memory = $2 }
  END { show() }')
part status
printf '%s\n' "$status"

part clock
ticks=$(getconf CLK_TCK 2>/dev/null)
cores=$(nproc 2>/dev/null || grep -c '^processor' /proc/cpuinfo 2>/dev/null)
memory=$(awk '/^MemTotal:/ { print $2; exit }' /proc/meminfo 2>/dev/null)
echo "${ticks:--} ${cores:--} ${memory:--}"

part view
# При hidepid обычный пользователь не прочтёт чужой процесс, а PID 1 — чужой.
all=no
{ read -r line < /proc/1/stat; } 2>/dev/null && all=yes
echo "$(id -u) $all"

part path
pid=$$
# Дерево неглубоко, а обход не должен зависнуть.
steps=0
while [ "${pid:-0}" -gt 0 ] 2>/dev/null && [ "$steps" -lt 64 ]; do
  echo "$pid"
  steps=$((steps + 1))
  pid=$(awk '/^PPid:/ { print $2; exit }' "/proc/$pid/status" 2>/dev/null)
done

part users
# Имена могут жить не в /etc/passwd, а в каталоге организации.
ids=$(printf '%s\n' "$status" | awk '$2 != "" && !met[$2]++ { print $2 }')
# Без номеров getent перечислил бы всех.
if [ -z "$ids" ]; then :
elif command -v getent >/dev/null 2>&1; then getent passwd $ids
else
  IDS=$ids awk -F : 'BEGIN { split(ENVIRON["IDS"], list, /[ \n]+/); for (i in list) wanted[list[i]] = 1 } $3 in wanted' /etc/passwd
fi 2>/dev/null | awk -F : '{ print $3, $1 }'

part commands
head -c "$command_bytes" /proc/[0-9]*/cmdline 2>/dev/null
exit 0
