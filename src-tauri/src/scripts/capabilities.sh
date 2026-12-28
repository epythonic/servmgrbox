# Что есть на сервере из того, от чего зависят разделы приложения: система,
# архитектура, systemd, Docker или Podman, sudo, cron, журнал, менеджер пакетов.
#
# Вывод — строки «ключ, табуляция, значение». Программа, найденная на сервере,
# даёт строку `command`. Чего нет, того в выводе нет или значение пусто; код
# выхода не важен. Ничего не меняет и не требует root.
# Скрипт рассчитан на POSIX sh и работает на BusyBox и GNU.

# Печатает одну строку ответа.
tell() { printf '%s\t%s\n' "$1" "$2"; }

# Есть ли такая программа.
has() { command -v "$1" >/dev/null 2>&1; }

# Удалась ли команда: true или false.
answer() { if "$@" >/dev/null 2>&1; then echo true; else echo false; fi; }

# Название системы, как она сама себя называет. Её описание — тоже скрипт,
# поэтому функция выполняется в подоболочке: испорченный файл обрывает только её,
# а не всю пробу.
system_name() (
  for description in /etc/os-release /usr/lib/os-release; do
    [ -r "$description" ] || continue
    . "$description" >/dev/null
    printf '%s' "${PRETTY_NAME:-${NAME:-}}"
    exit
  done
)

# Пользователь соединения — root.
is_root() { [ "$(id -u)" = 0 ]; }

# Память syslogd читается. Без ключей: их набор у logread из BusyBox и из OpenWrt
# разный.
reads_syslog() { has logread && logread; }

# Первый найденный менеджер пакетов.
package_manager() {
  for manager in apt-get dnf yum zypper pacman apk; do
    has "$manager" || continue
    echo "$manager"
    return
  done
}

system=$(system_name 2>/dev/null)
tell distro "${system:-$(uname -s 2>/dev/null)}"
tell architecture "$(uname -m 2>/dev/null)"
# systemctl без работающего systemd (например, в контейнере) службами не управляет.
if [ -d /run/systemd/system ] && has systemctl; then tell command systemctl; fi
for program in docker podman sudo journalctl crontab; do
  if has "$program"; then tell command "$program"; fi
done
tell root "$(answer is_root)"
tell logread "$(answer reads_syslog)"
tell packageManager "$(package_manager)"
