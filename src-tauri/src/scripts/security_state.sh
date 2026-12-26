# Защищён ли сервер: что можно обновить, откуда приходят исправления, до какого
# дня выпуск поддерживают и ставятся ли обновления сами. Перед ним стоят
# package_common.sh, package_upgrades.sh, auto_updates.sh и reboot_need.sh.
# Ничего не меняет, root не нужен.
#
#   MARK    метка строк, делящих вывод на части (script_output.rs)
#
# Части:
#
#   manager     «apt», «apk», имя другого менеджера или пусто
#   части package_upgrades.sh, если менеджер поддерживается
#   sources     по строке на загруженный источник исправлений безопасности:
#               когда он менялся, в секундах Unix, или «?»
#   now         часы сервера в секундах Unix
#   release     ID, кодовое имя и название системы, по строке на каждое
#   support-end день конца поддержки из /etc/os-release, если он там есть
#   support     заголовок и строка о выпуске из /usr/share/distro-info, если есть
#   части auto_updates.sh, если менеджер — APT
#   и части reboot_need.sh: нужна ли перезагрузка
#
# FAKE_ROOT — корень для сценариев, на сервере он пуст. Код выхода 0.
mark=$1
part() { printf '%s %s\n' "$mark" "$1"; }

# security_sources: даты загруженных источников исправлений. Спрашивается сам
# APT, а не папка списков: в ней остаются и файлы источников, которых в настройках
# уже нет. Источник узнаётся по имени выпуска, а не по адресу: зеркала
# называются как угодно.
security_sources() {
  apt-get indextargets --format '$(FILENAME)|$(METAKEY)|$(RELEASE)|$(SUITE)|$(LABEL)' 'Created-By: Packages' 2>/dev/null | while IFS='|' read -r file key release suite label; do
    case $release/$suite/$label in
      *-security/* | */updates/* | */Debian-Security) ;;
      *) continue ;;
    esac
    # Имя файла — адрес папки выпуска, «_» и путь списка внутри неё.
    base=${file%"$(printf %s "$key" | tr / _)"*}
    changed=
    for candidate in "${base}InRelease" "${base}Release"; do
      [ -r "$candidate" ] || continue
      changed=$(sed -n 's/^Date: //p' "$candidate" | head -n 1)
      break
    done
    if [ -n "$changed" ]; then date -d "$changed" +%s 2>/dev/null || echo '?'; else echo '?'; fi
  done | sort -u
}

part manager
echo "$manager"
package_upgrades
if [ "$manager" = apt ]; then
  part sources
  security_sources
fi
part now
date +%s
(
  ID= VERSION_CODENAME= PRETTY_NAME= SUPPORT_END=
  . "${FAKE_ROOT:-}/etc/os-release" 2>/dev/null
  part release
  printf '%s\n%s\n%s\n' "$ID" "$VERSION_CODENAME" "$PRETTY_NAME"
  if [ -n "$SUPPORT_END" ]; then
    part support-end
    printf '%s\n' "$SUPPORT_END"
  fi
  table=${FAKE_ROOT:-}/usr/share/distro-info/$ID.csv
  if [ -n "$ID" ] && [ -n "$VERSION_CODENAME" ] && [ -r "$table" ]; then
    part support
    head -n 1 "$table"
    CODENAME=$VERSION_CODENAME awk -F , '$3 == ENVIRON["CODENAME"]' "$table"
  fi
)
if [ "$manager" = apt ]; then auto_updates; fi
reboot_need
exit 0
