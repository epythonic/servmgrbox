# Сведения об одной службе systemd и последние строки её журнала.
#
#   MARK NAME
#
# Перед этим текстом стоят service_access.sh и journal_access.sh. MARK — случайное
# слово из букв и цифр, которым начинаются строки, делящие вывод на части.
#
#   MARK properties   строки `systemctl show`: свойство, знак равенства, значение
#   MARK journal      последние 60 строк журнала службы; части нет, если
#                     на сервере нет journalctl
#   MARK visibility   `full` или `own`: все ли записи журнала видны этому
#                     пользователю; части нет вместе с journal
#   MARK access       имя службы, через которую пришло соединение, если известно
#   MARK end
#
# Время спрашивается числом секунд (`--timestamp=unix`); systemd, который
# этого не умеет, отдаёт его текстом. Службы, которой нет, systemd описывает
# тоже: у неё LoadState=not-found.
#
# Коды выхода: 0 (на сервере без systemd вывода нет совсем); 64 неверные
# аргументы; остальное — код systemctl, причина в stderr.
# Ничего не меняет. Скрипт рассчитан на POSIX sh.
mark=$1
name=$2
case "$mark" in ''|*[!A-Za-z0-9]*) echo 'Invalid mark' >&2; exit 64 ;; esac
case "$name" in ''|-*|*[!A-Za-z0-9:_.@\\-]*) echo 'Invalid unit name' >&2; exit 64 ;; esac
command -v systemctl >/dev/null 2>&1 && [ -d "${SYSTEMD_RUN_DIR:-/run/systemd/system}" ] || exit 0
wanted=Id,Description,LoadState,ActiveState,SubState,UnitFileState,FragmentPath,MainPID,MemoryCurrent,TasksCurrent,ExecStart,Result,ExecMainStatus,CanReload,ActiveEnterTimestamp,InactiveEnterTimestamp
properties=$(LC_ALL=C systemctl show --no-pager --timestamp=unix -p "$wanted" -- "$name" 2>/dev/null) \
  || properties=$(LC_ALL=C systemctl show --no-pager -p "$wanted" -- "$name") || exit $?
printf '%s properties\n%s\n' "$mark" "$properties"
if command -v journalctl >/dev/null 2>&1; then
  printf '%s journal\n' "$mark"
  # Журнал, который читать нельзя или нечем, — не ошибка сведений.
  LC_ALL=C journalctl -u "$name" -n 60 --no-pager -o short-iso 2>/dev/null || :
  printf '%s visibility\n' "$mark"
  journal_access
fi
printf '%s access\n' "$mark"
access_unit
printf '%s end\n' "$mark"
