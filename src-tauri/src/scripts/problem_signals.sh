# Признаки бед сервера, которые читаются раз в минуту: память, нагрузка, упавшие
# службы, а для сводки в списке серверов ещё время работы. За этим текстом приложение ставит file_systems.sh: его строки — часть
# disks. Ничего не меняет, root не нужен. Рассчитан на POSIX sh, BusyBox и GNU.
#
#   mark    метка строк, делящих вывод на части; её задаёт строка перед скриптом
#
# Части:
#
#   memory           /proc/meminfo
#   load             /proc/loadavg
#   uptime           /proc/uptime
#   cores            число ядер
#   services         есть, если на сервере systemd и он ответил: службы в сбое,
#                    строками `systemctl list-units`
#   services-unread  есть вместо неё, если systemd не ответил: что он сказал
#   disks            строки file_systems.sh
#
# Чего сервер не сообщил, то остаётся пустым. FAKE_ROOT — корень для сценариев,
# на сервере он пуст.
part() { printf '%s %s\n' "$mark" "$1"; }

part memory
cat "${FAKE_ROOT:-}/proc/meminfo" 2>/dev/null
part load
cat "${FAKE_ROOT:-}/proc/loadavg" 2>/dev/null
part uptime
cat "${FAKE_ROOT:-}/proc/uptime" 2>/dev/null
part cores
nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null
if command -v systemctl >/dev/null 2>&1 && [ -d "${FAKE_ROOT:-}/run/systemd/system" ]; then
  if failed=$(LC_ALL=C systemctl list-units --type=service --state=failed --all --plain --no-legend --no-pager 2>&1); then
    part services
    printf '%s\n' "$failed"
  else
    part services-unread
    printf '%s\n' "$failed" | tail -n 5
  fi
fi
part disks
