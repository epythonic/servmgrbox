# Сведения для обзора сервера: имя, память, диски, время работы, сеть и
# процессор. Что есть на сервере, выясняет отдельный скрипт, capabilities.sh.
#
# Каждый раздел начинается строкой __SERVMGRBOX_OVERVIEW_V1__ИМЯ. Чего сервер не
# сообщил, то остаётся пустым: ни нулей, ни слов-заглушек скрипт не печатает.
# Код выхода не важен. Ничего не меняет и не требует root.
# Скрипт рассчитан на POSIX sh и работает на BusyBox и GNU.
marker() { printf '\n__SERVMGRBOX_OVERVIEW_V1__%s\n' "$1"; }

cpu_before=$(awk '/^cpu / {print $2,$3,$4,$5,$6,$7,$8,$9; exit}' /proc/stat 2>/dev/null)

marker profile
hostname_value=$(hostname 2>/dev/null || uname -n 2>/dev/null)
kernel_value=$(uname -r 2>/dev/null)
printf 'hostname\t%s\n' "$hostname_value"
printf 'kernel\t%s\n' "$kernel_value"

marker memory
cat /proc/meminfo 2>/dev/null || true

marker storage
df -Pk 2>/dev/null || df -kP 2>/dev/null || true

# Точки монтирования готовых образов (snap, ISO). Образ всегда занят целиком и
# места не требует, поэтому заполненным диском его считать нельзя.
marker images
awk '$3 ~ /^(squashfs|erofs|cramfs|iso9660|udf|fuse\.snapfuse|fuse\.squashfuse(_ll)?)$/ {print $2}' /proc/mounts 2>/dev/null || true

marker uptime
# Две строки всегда: время работы и нагрузка. Пустая строка значит «не прочитано».
awk '{print int($1); exit}' /proc/uptime 2>/dev/null || printf '\n'
cat /proc/loadavg 2>/dev/null || printf '\n'

marker network
network_value=
if command -v ip >/dev/null 2>&1; then
  network_value=$(ip -o addr show scope global 2>/dev/null || true)
fi
if [ -z "$network_value" ]; then network_value=$(hostname -I 2>/dev/null || true); fi
printf '%s\n' "$network_value"

if ! sleep 0.25 2>/dev/null; then sleep 1 2>/dev/null || true; fi
marker cpu
printf 'before\t%s\n' "$cpu_before"
printf 'after\t'
awk '/^cpu / {print $2,$3,$4,$5,$6,$7,$8,$9; exit}' /proc/stat 2>/dev/null
printf '\n'
printf 'cores\t'
(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || awk '/^processor[[:space:]]*:/ {count++} END {print count+0}' /proc/cpuinfo 2>/dev/null || printf '\n')
printf 'model\t'
awk -F: '/model name|Hardware|Processor/ {gsub(/^[[:space:]]+/, "", $2); if ($2 != "") {print $2; exit}}' /proc/cpuinfo 2>/dev/null
