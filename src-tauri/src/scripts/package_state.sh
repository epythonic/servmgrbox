# Состояние пакетов сервера. Перед ним стоят package_common.sh,
# package_upgrades.sh и reboot_need.sh. Ничего не меняет, root не нужен.
#
#   MARK    метка строк, делящих вывод на части (script_output.rs)
#
# Части:
#
#   manager     «apt», «apk», имя другого менеджера или пусто
#   installed   имя, архитектура, версия, состояние, описание через табуляцию.
#               Состояние: у dpkg — его три знака, у apk — знаки поломки
#   work        «idle», «busy ПРОГРАММА», «unknown»
#   interrupted есть, если dpkg оборван на середине
#   части package_upgrades.sh: что можно обновить
#   и части reboot_need.sh: нужна ли перезагрузка
#
# Код выхода 0. Непрочитанная база установленных пакетов — код 1.
mark=$1
part() { printf '%s %s\n' "$mark" "$1"; }

part manager
echo "$manager"
# Работа читается до списка и после него: пакет, который в это время
# настраивался, не должен выглядеть сломанным.
before=$(work)
case $manager in
  apt)
    part installed
    dpkg-query -W -f='${Package}\t${Architecture}\t${Version}\t${db:Status-Abbrev}\t${binary:Summary}\n' || exit 1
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
    ;;
esac
package_upgrades
part work
if [ "$before" = idle ]; then work; else echo "$before"; fi
reboot_need
exit 0
