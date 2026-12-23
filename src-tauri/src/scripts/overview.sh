# Сведения для обзора сервера: имя, возможности, память, диски, время работы,
# сеть и процессор.
#
# Каждый раздел начинается строкой __SERVMGRBOX_OVERVIEW_V1__ИМЯ. Чего на сервере
# нет, то остаётся пустым; код выхода не важен. Ничего не меняет.
# Скрипт рассчитан на POSIX sh.
marker() { printf '\n__SERVMGRBOX_OVERVIEW_V1__%s\n' "$1"; }

cpu_before=$(awk '/^cpu / {print $2,$3,$4,$5,$6,$7,$8,$9; exit}' /proc/stat 2>/dev/null)

marker profile
hostname_value=$(hostname 2>/dev/null || uname -n 2>/dev/null)
kernel_value=$(uname -r 2>/dev/null)
printf 'hostname\t%s\n' "${hostname_value:-unknown}"
printf 'kernel\t%s\n' "${kernel_value:-unknown}"

marker capabilities
printf 'distro\t'
os_release=
if [ -r /etc/os-release ]; then os_release=/etc/os-release
elif [ -r /usr/lib/os-release ]; then os_release=/usr/lib/os-release
fi
if [ -n "$os_release" ]; then
  . "$os_release"
  printf '%s' "${PRETTY_NAME:-${NAME:-Linux}}"
else
  uname -s 2>/dev/null || printf Linux
fi
printf '\narchitecture\t'
uname -m 2>/dev/null || printf unknown
if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
  printf 'command\tsystemctl\n'
fi
for name in docker podman sudo ss netstat journalctl crontab; do
  if command -v "$name" >/dev/null 2>&1; then printf 'command\t%s\n' "$name"; fi
done
printf 'root\t'
if [ "$(id -u 2>/dev/null)" = 0 ]; then printf true; else printf false; fi
printf '\nlogread\t'
if command -v logread >/dev/null 2>&1 && logread -l 1 >/dev/null 2>&1; then printf true; else printf false; fi
printf '\ncoreutils\t'
case "$(ls --version 2>/dev/null | sed -n '1p')" in
  *'GNU coreutils'*) printf GNU ;;
  *) if command -v busybox >/dev/null 2>&1; then printf BusyBox; else printf POSIX/other; fi ;;
esac
printf '\npackageManager\t'
for name in apt-get dnf yum zypper pacman apk; do
  if command -v "$name" >/dev/null 2>&1; then printf '%s' "$name"; break; fi
done
printf '\n'

marker memory
cat /proc/meminfo 2>/dev/null || true

marker storage
df -Pk 2>/dev/null || df -kP 2>/dev/null || true

marker uptime
awk '{print int($1); exit}' /proc/uptime 2>/dev/null || printf '0\n'
cat /proc/loadavg 2>/dev/null || printf '0 0 0\n'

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
(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || awk '/^processor[[:space:]]*:/ {count++} END {print count+0}' /proc/cpuinfo 2>/dev/null || printf 1)
printf 'model\t'
awk -F: '/model name|Hardware|Processor/ {gsub(/^[[:space:]]+/, "", $2); if ($2 != "") {print $2; exit}}' /proc/cpuinfo 2>/dev/null
