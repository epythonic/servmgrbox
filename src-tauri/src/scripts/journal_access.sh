# Определяет, все ли записи журнала systemd видит этот пользователь.
#
# Не запускается сам: его текст стоит перед log_source.sh и service_details.sh и
# даёт им функцию journal_access.
#
# journal_access печатает `full` (видны все записи) или `own` (journalctl покажет
# только записи этого пользователя, ответит нулём и об остальных промолчит:
# узнать это по его выводу нельзя). Ничего не меняет: смотрит только на права
# файлов. Рассчитан на POSIX sh.
journal_access() {
  if [ "$(id -u)" = 0 ]; then echo full; return 0; fi
  for journal_file in "${JOURNAL_ROOT:-}"/var/log/journal/*/system.journal "${JOURNAL_ROOT:-}"/run/log/journal/*/system.journal; do
    if [ -r "$journal_file" ]; then echo full; return 0; fi
  done
  echo own
}
