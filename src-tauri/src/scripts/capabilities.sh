# Что есть на сервере из того, от чего зависят разделы приложения: система,
# архитектура, systemd, Docker или Podman, sudo, cron, журнал, менеджер пакетов.
#
# Вывод — строки «ключ, табуляция, значение». Программа, найденная на сервере,
# даёт строку `command`. Чего нет, того в выводе нет или значение пусто; код
# выхода не важен. Ничего не меняет и не требует root.
# Скрипт рассчитан на POSIX sh и работает на BusyBox и GNU.

# Описание системы — тоже скрипт. Оно выполняется в подоболочке: испорченный
# файл обрывает только её, а не всю пробу.
system=
os_release=
if [ -r /etc/os-release ]; then os_release=/etc/os-release
elif [ -r /usr/lib/os-release ]; then os_release=/usr/lib/os-release
fi
if [ -n "$os_release" ]; then
  system=$({ . "$os_release" >/dev/null; printf '%s' "${PRETTY_NAME:-${NAME:-}}"; } 2>/dev/null)
fi
if [ -z "$system" ]; then system=$(uname -s 2>/dev/null); fi
printf 'distro\t%s' "$system"
printf '\narchitecture\t'
uname -m 2>/dev/null || true
printf '\n'
# systemctl без работающего systemd (например, в контейнере) службами не управляет.
if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
  printf 'command\tsystemctl\n'
fi
for name in docker podman sudo journalctl crontab; do
  if command -v "$name" >/dev/null 2>&1; then printf 'command\t%s\n' "$name"; fi
done
printf 'root\t'
if [ "$(id -u 2>/dev/null)" = 0 ]; then printf true; else printf false; fi
# Без ключей: их набор у logread из BusyBox и из OpenWrt разный.
printf '\nlogread\t'
if command -v logread >/dev/null 2>&1 && logread >/dev/null 2>&1; then printf true; else printf false; fi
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
