# Узнаёт до чтения, откуда взять журнал и хватает ли на него прав.
#
#   system
#   file PATH
#
# Перед этим текстом стоит journal_access.sh. Ответ — одна строка:
#
#   journal full     journald, видны все записи
#   journal own      journald, видны только записи этого пользователя
#   buffer lines     память syslogd; logread умеет отдать последние строки
#   buffer whole     то же, но logread отдаёт только всё сразу (BusyBox)
#   readable PATH    файл, который можно читать
#   denied PATH      файл есть или может быть, но доступ к нему закрыт
#   other PATH       это папка, устройство или канал, а не файл
#   missing PATH     такого файла нет
#   none             системного журнала нет
#
# Ничего не меняет. Скрипт рассчитан на POSIX sh; для файла внутри контейнера он
# работает и там.

# Печатает, что известно о файле.
about() {
  if [ -f "$1" ]; then
    if [ -r "$1" ]; then echo "readable $1"; else echo "denied $1"; fi
    return 0
  fi
  if [ -e "$1" ]; then echo "other $1"; return 0; fi
  # Папка, в которую нельзя войти, скрывает и то, есть ли в ней файл.
  about_folder=${1%/*}
  while [ -n "$about_folder" ] && [ ! -d "$about_folder" ]; do about_folder=${about_folder%/*}; done
  if [ -x "${about_folder:-/}" ]; then echo "missing $1"; else echo "denied $1"; fi
}

case "$1" in
  file) about "$2" ;;
  system)
    # journalctl без самого journald (например, в контейнере) показывать нечего.
    if command -v journalctl >/dev/null 2>&1; then
      for folder in "${JOURNAL_ROOT:-}/run/systemd/journal" "${JOURNAL_ROOT:-}"/var/log/journal/* "${JOURNAL_ROOT:-}"/run/log/journal/*; do
        if [ -d "$folder" ]; then echo "journal $(journal_access)"; exit 0; fi
      done
    fi
    if command -v logread >/dev/null 2>&1; then
      if logread -l 1 >/dev/null 2>&1; then echo 'buffer lines'; exit 0; fi
      if logread >/dev/null 2>&1; then echo 'buffer whole'; exit 0; fi
    fi
    for file in "${JOURNAL_ROOT:-}/var/log/messages" "${JOURNAL_ROOT:-}/var/log/syslog"; do
      if [ -f "$file" ]; then about "$file"; exit 0; fi
    done
    echo none
    ;;
  *) echo 'Invalid source' >&2; exit 64 ;;
esac
