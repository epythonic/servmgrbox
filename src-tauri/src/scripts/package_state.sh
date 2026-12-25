# Состояние пакетов сервера. Перед ним стоит package_common.sh. Ничего не
# меняет, root не нужен.
#
#   MARK    метка строк, делящих вывод на части (script_output.rs)
#
# Части:
#
#   manager     «apt», «apk», имя другого менеджера или пусто
#   native      архитектура сервера по мнению dpkg
#   installed   имя, архитектура, версия, состояние, описание через табуляцию.
#               Состояние: у dpkg — его три знака, у apk — знаки поломки
#   upgrades    вывод `apt list --upgradable` или `apk list --upgradable`
#               вместе с предупреждениями о репозиториях
#   failed      что ответил менеджер, если обновления прочитать не удалось
#   held        имена, которым /etc/apk/world не даёт обновиться (у dpkg это
#               состояние «h»)
#   lists       время обновления списков в секундах Unix или «missing»
#   work        «idle», «busy ПРОГРАММА», «unknown»
#   interrupted есть, если dpkg оборван на середине
#   reboot      есть, если сервер отметил, что нужна перезагрузка
#
# Код выхода 0. Непрочитанная база установленных пакетов — код 1.
mark=$1
part() { printf '%s %s\n' "$mark" "$1"; }

# newest FILE...: время самого нового из файлов; ничего, если их нет
newest() { stat -c %Y "$@" 2>/dev/null | sort -n | tail -n 1; }

# pinned NAME RANGE: не даёт ли условие из world обновить пакет. Точная версия
# не даёт никогда, `>` не мешает, а о верхней границе спрашивают сам apk: он
# один знает, как сравнить версии.
pinned() {
  case $2 in
    *'<'* | *'~'*)
      printf '%s\n' "$answer" | NAME=$1 awk '
        index($1, ENVIRON["NAME"] "-") == 1 && substr($1, length(ENVIRON["NAME"]) + 2) ~ /^[0-9][^-]*-r[0-9]+$/ { found = 1 }
        END { exit !found }
      ' || return 1
      ! apk upgrade -s -- "$1" 2>/dev/null | grep -qF " Upgrading $1 ("
      ;;
    *'>'*) return 1 ;;
  esac
}

part manager
echo "$manager"
# Работа читается до списка и после него: пакет, который в это время
# настраивался, не должен выглядеть сломанным.
before=$(work)
case $manager in
  apt)
    part native
    dpkg --print-architecture
    part installed
    dpkg-query -W -f='${Package}\t${Architecture}\t${Version}\t${db:Status-Abbrev}\t${binary:Summary}\n' || exit 1
    if answer=$(apt list --upgradable 2>&1); then
      part upgrades
      printf '%s\n' "$answer"
    else
      part failed
      printf '%s\n' "$answer" | tail -n 20
    fi
    part lists
    if [ -n "$(find /var/lib/apt/lists -maxdepth 1 -name '*_Packages*' 2>/dev/null | head -n 1)" ]; then
      # Дата самого каталога не меняется, если новых списков не нашлось.
      newest /var/lib/apt/lists/partial /var/lib/apt/lists
    else
      echo missing
    fi
    if interrupted; then part interrupted; fi
    ;;
  apk)
    part installed
    awk '
      function flush() { if (name != "") printf "%s\t%s\t%s\t%s\t%s\n", name, arch, version, broken, text; name = arch = version = broken = text = "" }
      /^$/ { flush(); next }
      { value = substr($0, 3) }
      /^P:/ { name = value }
      /^V:/ { version = value }
      /^A:/ { arch = value }
      /^T:/ { text = value }
      /^f:/ { broken = value }
      END { flush() }
    ' "$apk_base/installed" || exit 1
    if answer=$(apk list --upgradable 2>&1); then
      part upgrades
      printf '%s\n' "$answer"
    else
      part failed
      printf '%s\n' "$answer" | tail -n 20
    fi
    part held
    sed -n 's/^\([A-Za-z0-9][A-Za-z0-9+._-]*\)\([=<>~].*\)/\1 \2/p' /etc/apk/world | while read -r name range; do
      if pinned "$name" "$range"; then echo "$name"; fi
    done
    part lists
    # Списки местных репозиториев (путь вместо адреса) apk не копирует.
    time=$(newest /var/cache/apk/APKINDEX.* /etc/apk/cache/APKINDEX.* \
      $(sed -n "s|^/.*|&/$(apk --print-arch)/APKINDEX.tar.gz|p" /etc/apk/repositories))
    echo "${time:-missing}"
    ;;
esac
part work
if [ "$before" = idle ]; then work; else echo "$before"; fi
if [ -e /run/reboot-required ] || [ -e /var/run/reboot-required ]; then part reboot; fi
exit 0
