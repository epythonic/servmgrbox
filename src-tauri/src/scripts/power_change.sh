# Назначает, отменяет или начинает перезагрузку и выключение. Перед ним стоят
# package_common.sh и power_common.sh. Нужен root.
#
# Запускается через over_stdin: `mark` — метка строк ответа, `work` — задание:
#
#   schedule reboot|poweroff MINUTES   назначить со сроком
#   now reboot|poweroff                начать сразу
#   cancel ВИД TIME                    отменить назначенное, если это оно и есть;
#                                      TIME — в микросекундах, как его назвал logind
#
# Каждая строка ответа начинается с метки:
#
#   refused ПРИЧИНА [ПРОГРАММА]   ничего не сделано: busy, occupied, changed,
#                                 noTimer, held (сервер отказал из-за программы,
#                                 которая просит его не выключать)
#   done                          назначено или отменено
#   started                       команда уходит серверу: дальше связь прервётся
#   failed                        сервер ответил ошибкой, она в stderr
says() { printf '%s %s\n' "$mark" "$*"; }

# refuse REASON...: сказать причину и закончить, ничего не сделав
refuse() { says refused "$@"; exit 0; }

# explain: назвать причину, когда сервер отказал. systemd 257 и новее отказывает
# и root, пока какая-нибудь программа просит не выключать сервер; прежние его
# слушаются.
explain() { if held; then says refused held; else says failed; fi; }

# held: есть ли такая программа. Нужно только для объяснения отказа.
held() { logind call ListInhibitors 2>/dev/null | grep -q '"[^" ]*shutdown[^" ]*" .* "block"'; }

set -- $work
action=$1 kind=$2 detail=${3:-}
case $action-$kind in
  cancel-* | *-reboot | *-poweroff) ;;
  *) echo "Unknown action" >&2; says failed; exit 0 ;;
esac

current=
if has_systemd; then current=$(planned); fi
# Время нужно и для сравнения: чужой план того же вида — другой план.
case $current in
  '' | *' "" '*) current= ;;
  *) current=$(printf '%s\n' "$current" | sed 's/^([a-z]*) "\([^"]*\)" \([0-9]*\).*$/\1 \2/') ;;
esac

if [ "$action" = cancel ]; then
  [ "$current" = "$kind $detail" ] || refuse changed
  if logind call CancelScheduledShutdown >/dev/null; then says done; else says failed; fi
  exit 0
fi

# Работа менеджера пакетов, оборванная перезагрузкой, оставляет систему
# недоустановленной.
busy=$(package_work)
case $busy in 'busy '*) refuse "$busy" ;; esac
[ -z "$current" ] || refuse occupied

if [ "$action" = schedule ]; then
  has_systemd && planned >/dev/null || refuse noTimer
  logind call SetWallMessage sb 'Scheduled by servmgrbox' true >/dev/null 2>&1
  time=$((($(date +%s) + detail * 60) * 1000000))
  if logind call ScheduleShutdown st "$kind" "$time" >/dev/null; then says done; else explain; fi
  exit 0
fi

# starts: сказать о начале и дать слову дойти. Если связь оборвётся вместе с ним,
# библиотека SSH отдаст только обрыв, и начатое выглядело бы неизвестным.
starts() { says started; sleep 1; }

# Дальше ответа может не быть: слово о начале уходит раньше команды.
if has_systemd; then
  starts
  systemctl "$kind"
elif command -v "$kind" >/dev/null 2>&1; then
  starts
  "$kind"
else
  echo "This server has no $kind command" >&2
  false
fi || explain
exit 0
