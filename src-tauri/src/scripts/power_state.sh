# Что известно о перезагрузке сервера. Перед ним стоят package_common.sh,
# power_common.sh, power_boot.sh, service_access.sh и reboot_need.sh. Ничего не
# меняет, root не нужен.
#
#   MARK    метка строк, делящих вывод на части (script_output.rs)
#
# Части, кроме частей reboot_need.sh:
#
#   clock        часы сервера, секунды Unix
#   boot         признак загрузки, две строки (power_boot.sh)
#   timer        кто держит срок: «logind» или «none»
#   plan         назначенное словами logind; части нет, если узнать не удалось
#   plan-message сообщение назначенного словами logind
#   closed       есть, если вход обычных пользователей уже закрыт
#   people       ответ `who`; части нет, если такой программы нет
#   holding      ответ ListInhibitors: кто просит не выключать сервер
#   work         «idle», «busy ПРОГРАММА», «unknown»
#   interrupted  есть, если установка пакетов оборвана
#   access       служба, через которую пришло соединение; может быть пусто
#   autostart    запускается ли она сама: «yes», «no», «unknown»
#
# Код выхода 0.
mark=$1
part() { printf '%s %s\n' "$mark" "$1"; }

# autostart UNIT: запустится ли служба доступа после перезагрузки. Её может
# запускать и сокет, тогда сама она выключена.
autostart() {
  if [ -z "$1" ] || ! has_systemd; then echo unknown; return; fi
  base=${1%.service}
  sockets="${base%%@*}.socket $(systemctl show -p TriggeredBy --value -- "$1" 2>/dev/null)"
  for unit in "$1" $sockets; do
    case $(systemctl is-enabled -- "$unit" 2>/dev/null) in
      enabled | alias | generated) echo yes; return ;;
    esac
  done
  case $(systemctl is-enabled -- "$1" 2>/dev/null) in
    # enabled-runtime живёт до перезагрузки.
    disabled | enabled-runtime | masked | masked-runtime | linked | linked-runtime) ;;
    *) echo unknown; return ;;
  esac
  # Выключенную службу могла позвать другая.
  if [ -n "$(systemctl show -p WantedBy -p RequiredBy --value -- "$1" 2>/dev/null | tr -d '\n')" ]; then
    echo unknown
  else
    echo no
  fi
}

part clock
date +%s
part boot
boot_sign
if plan=$(has_systemd && planned); then
  part timer
  echo logind
  part plan
  printf '%s\n' "$plan"
  part plan-message
  logind get-property WallMessage 2>/dev/null
  if holding=$(logind call ListInhibitors 2>/dev/null); then
    part holding
    printf '%s\n' "$holding"
  fi
else
  part timer
  echo none
fi
if [ -e /run/nologin ] || [ -e /etc/nologin ]; then part closed; fi
if command -v who >/dev/null 2>&1; then
  part people
  who 2>/dev/null | head -n 50
fi
before=$(package_work)
if [ "$before" = idle ] && interrupted; then part interrupted; fi
part work
if [ "$before" = idle ]; then package_work; else echo "$before"; fi
unit=$(access_unit)
part access
printf '%s\n' "$unit"
part autostart
autostart "$unit"
reboot_need
part end
exit 0
