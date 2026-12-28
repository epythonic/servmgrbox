# Сведения для обзора сервера: имя, память, время работы, сеть и процессор. Что
# есть на сервере, выясняет отдельный скрипт, capabilities.sh.
#
# Перед скриптом приложение задаёт mark — слово, с которого начинается строка
# «метка, пробел, имя части» перед каждой частью. Чего сервер не сообщил, то
# остаётся пустым: ни нулей, ни слов-заглушек скрипт не печатает. Код выхода не
# важен. Ничего не меняет и не требует root.
# Скрипт рассчитан на POSIX sh и работает на BusyBox и GNU.
part() { printf '\n%s %s\n' "$mark" "$1"; }
# Счётчики времени всех процессоров вместе, как их пишет ядро.
ticks() { sed -n 's/^cpu  *//p' /proc/stat 2>/dev/null; }

# Загрузка — разница двух замеров. Первый снят до остальной работы, чтобы меньше
# ждать перед вторым.
earlier=$(ticks)

part profile
printf 'hostname\t%s\nkernel\t%s\n' "$(uname -n 2>/dev/null)" "$(uname -r 2>/dev/null)"

part memory
cat /proc/meminfo 2>/dev/null || true

part uptime
# Две строки всегда: время работы и нагрузка. Пустая строка значит «не прочитано».
awk '{print int($1); exit}' /proc/uptime 2>/dev/null || printf '\n'
cat /proc/loadavg 2>/dev/null || printf '\n'

part network
# Без программы ip остаются адреса без имён интерфейсов.
addresses=$(ip -o addr show scope global 2>/dev/null)
printf '%s\n' "${addresses:-$(hostname -I 2>/dev/null)}"

# Дробных секунд POSIX не обещает.
sleep 0.25 2>/dev/null || sleep 1
part cpu
printf 'before\t%s\nafter\t%s\n' "$earlier" "$(ticks)"
printf 'cores\t%s\n' "$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || grep -c '^processor' /proc/cpuinfo 2>/dev/null)"
# Модель x86 пишет в model name, а ядра ARM — в Hardware или Processor, иногда
# пустой строкой. Нужна первая непустая.
printf 'model\t%s\n' "$(sed -n \
  -e 's/^model name[[:space:]]*:[[:space:]]*//p' \
  -e 's/^Hardware[[:space:]]*:[[:space:]]*//p' \
  -e 's/^Processor[[:space:]]*:[[:space:]]*//p' /proc/cpuinfo 2>/dev/null | sed '/./!d;q')"

# Дальше приложение дописывает file_systems.sh.
part disks
