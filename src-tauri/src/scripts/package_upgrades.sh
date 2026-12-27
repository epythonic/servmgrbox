# Обновления, исправления безопасности среди них и свежесть списков. Нужны
# «Пакетам» и «Обновлениям безопасности», поэтому читаются одинаково.
#
# Не запускается сам: его текст стоит после package_common.sh, а у скрипта за ним
# есть функция part. Ничего не меняет, root не нужен.
#
# package_upgrades печатает части:
#
#   native      архитектура сервера по мнению dpkg
#   upgrades    вывод `apt list --upgradable` или `apk list --upgradable`
#               вместе с предупреждениями о репозиториях
#   failed      что ответил менеджер, если обновления прочитать не удалось
#   fixes       имена пакетов, для которых вышло исправление безопасности; есть
#               только у APT
#   held        имена, которые администратор удерживает на текущей версии
#   lists       время обновления списков в секундах Unix или «missing»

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

# package_upgrades: части, перечисленные выше
package_upgrades() {
  case $manager in
    apt)
      part native
      native=$(dpkg --print-architecture)
      echo "$native"
      if answer=$(apt list --upgradable 2>&1); then
        part upgrades
        printf '%s\n' "$answer"
        part fixes
        fixes "$answer"
      else
        part failed
        printf '%s\n' "$answer" | tail -n 20
      fi
      part held
      dpkg-query -W -f='${db:Status-Want} ${Package} ${Architecture}\n' 2>/dev/null | NATIVE=$native awk '
        $1 == "hold" { print $2 ($3 == "all" || $3 == ENVIRON["NATIVE"] ? "" : ":" $3) }
      '
      part lists
      if [ -n "$(find /var/lib/apt/lists -maxdepth 1 -name '*_Packages*' 2>/dev/null | head -n 1)" ]; then
        # Дата самого каталога не меняется, если новых списков не нашлось.
        newest /var/lib/apt/lists/partial /var/lib/apt/lists
      else
        echo missing
      fi
      ;;
    apk)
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
}

# security_sources: часть sources — по строке на загруженный источник
# исправлений безопасности: когда он менялся, в секундах Unix, или «?». Есть
# только у APT.
security_sources() {
  [ "$manager" = apt ] || return 0
  part sources
  fix_targets | while IFS='|' read -r file key rest; do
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
