# Сведения об одном процессе, которых нет в списке. Ничего не меняет, root не
# нужен. Переменные окружения не читает: в них бывают пароли. Рассчитан на
# POSIX sh, BusyBox и GNU.
#
# Приложение ставит перед скриптом строку `mark=…` — метку строк, делящих вывод
# на части: в аргументах её увидел бы показываемый процесс.
#
#   PID START    номер и время запуска в тиках: по ним процесс узнаётся
#
# Части:
#
#   group    группа процессов (cgroup)
#   folder   рабочая папка, если её видно
#   program  файл программы, если его видно
#   command  командная строка; слова разделены нулевым байтом
#
# Код выхода 0; 43 — процесса уже нет или его номер занял другой.
pid=$1
start=$2
part() { printf '%s %s\n' "$mark" "$1"; }

# Время запуска: поля считаются от последней скобки, имя бывает любым.
started() { awk '{ line = line "\n" $0 } END { sub(/.*\) /, "", line); split(line, f, " "); print f[20] }' "/proc/$pid/stat" 2>/dev/null; }

[ "$(started)" = "$start" ] || exit 43

part group
found=
while IFS= read -r line; do
  # В прежней иерархии группу службы ведёт systemd.
  case $line in
    0::*) found=${line#0::} ;;
    *:name=systemd:*) found=${line#*:name=systemd:}; break ;;
  esac
done 2>/dev/null < "/proc/$pid/cgroup"
printf '%s\n' "$found"

part folder
readlink "/proc/$pid/cwd" 2>/dev/null
part program
readlink "/proc/$pid/exe" 2>/dev/null
part command
head -c 65536 "/proc/$pid/cmdline" 2>/dev/null
printf '\n'

# Номер мог перейти к другому процессу посреди чтения.
[ "$(started)" = "$start" ] || exit 43
