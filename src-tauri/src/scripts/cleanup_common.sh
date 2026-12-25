# Общее для скриптов очистки: сколько занимают журнал и скачанные файлы
# пакетов.
#
# Не запускается сам: его текст стоит перед cleanup_sizes.sh и cleanup_run.sh, а
# перед ним — package_common.sh. Ничего не меняет. Нужен root: часть папок
# закрыта. Рассчитан на POSIX sh, BusyBox и GNU.

# taken FOLDER...: занятое существующими папками, килобайт
taken() {
  total=0
  for folder in "$@"; do
    [ -d "$folder" ] || continue
    size=$(du -skL "$folder" 2>/dev/null | tail -n 1 | cut -f 1)
    total=$((total + ${size:-0}))
  done
  echo "$total"
}

# journal_size: место журнала systemd; ничего, если его здесь нет
journal_size() {
  command -v journalctl >/dev/null 2>&1 || return 0
  if [ -d /var/log/journal ] || [ -d /run/log/journal ]; then taken /var/log/journal /run/log/journal; fi
}

# download_folder: где менеджер держит скачанные пакеты; ничего, если он их не
# хранит. Кэш apk включает администратор, без него в /var/cache/apk лежат только
# списки пакетов.
download_folder() {
  case $manager in
    apt) echo /var/cache/apt/archives ;;
    apk) if [ -d /etc/apk/cache ]; then echo /etc/apk/cache; fi ;;
  esac
}
