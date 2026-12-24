# Все службы systemd: загруженные и те, чьи файлы установлены, но не загружены.
#
#   MARK [NAME...]
#
# NAME — службы, о которых спрошено отдельно: остановленный экземпляр шаблона
# (`имя@что-то.service`) systemd выгружает, а файла с его именем нет, поэтому сам
# по себе он в список не попал бы.
#
# Перед этим текстом стоит service_access.sh. MARK — случайное слово из букв
# и цифр: им начинаются строки, которые делят вывод на части, и текст systemd
# подделать их не может.
#
#   MARK units    строки `systemctl list-units` без знаков в начале
#   MARK idle     такие же строки для установленных служб, которых systemd не
#                 держит в памяти: остановленная служба с выключенным
#                 автозапуском из `list-units` пропадает
#   MARK files    автозапуск: имя и состояние из `systemctl list-unit-files`, а у
#                 экземпляров шаблонов — своё, из `systemctl show`: файл у них
#                 общий, а включён каждый отдельно
#   MARK access   имя службы, через которую пришло соединение, если известно
#   MARK end
#
# Службы, которой на сервере нет, а только упомянута в чужих настройках, в
# списке не будет, если она не упала.
#
# Коды выхода: 0 (на сервере без systemd вывода нет совсем); 64 неверные
# аргументы; остальное — код systemctl, причина в stderr.
# Ничего не меняет. Скрипт рассчитан на POSIX sh.
mark=$1
case "$mark" in ''|*[!A-Za-z0-9]*) echo 'Invalid mark' >&2; exit 64 ;; esac
shift
asked=
for name; do
  case "$name" in ''|-*|*[!A-Za-z0-9:_.@\\-]*) echo 'Invalid unit name' >&2; exit 64 ;; esac
  asked="$asked$name asked
"
done
command -v systemctl >/dev/null 2>&1 && [ -d "${SYSTEMD_RUN_DIR:-/run/systemd/system}" ] || exit 0
units=$(LC_ALL=C systemctl list-units --type=service --all --plain --no-legend --no-pager) || exit $?
files=$(LC_ALL=C systemctl list-unit-files --type=service --no-legend --no-pager) || exit $?
# Чего нет среди загруженных. Шаблон (`getty@.service`) сам не запускается, а
# псевдоним — второе имя службы, которая уже есть.
missing=$(printf '%s\n%s\n%s\n%s' "$units" "$mark" "$files" "$asked" | awk -v mark="$mark" '
  $0 == mark { installed = 1; next }
  !installed { for (i = 1; i <= 2; i++) if ($i ~ /\.service$/) loaded[$i] = 1; next }
  $1 ~ /\.service$/ && $1 !~ /@\.service$/ && $2 != "alias" && !($1 in loaded) { loaded[$1] = 1; print $1 }
')
# Загруженные экземпляры и те, о которых спрошено.
instances=$(printf '%s\n%s' "$units" "$asked" | awk '
  { for (i = 1; i <= 2; i++) if ($i ~ /@.+\.service$/ && !($i in seen)) { seen[$i] = 1; print $i } }
')
# Имена разделены переводами строк, пробелов и шаблонов оболочки в них нет.
set -f
IFS='
'
idle=
if [ -n "$missing" ]; then
  idle=$(LC_ALL=C systemctl show --no-pager -p Id -p Description -p LoadState -p ActiveState -p SubState -- $missing) || exit $?
fi
states=
if [ -n "$instances" ]; then
  states=$(LC_ALL=C systemctl show --no-pager -p Id -p UnitFileState -- $instances) || exit $?
fi
unset IFS
set +f
printf '%s units\n' "$mark"
# Знак состояния снимается и здесь: --plain мог его оставить.
printf '%s\n' "$units" | awk '
  { sub(/^ +/, "") }
  $1 !~ /\.service$/ { sub(/^[^ ]+ +/, "") }
  $1 !~ /\.service$/ { next }
  $3 == "failed" { print; next }
  $2 != "not-found" { rest = rest $0 "\n" }
  END { printf "%s", rest }
'
printf '%s idle\n' "$mark"
printf '%s\n' "$idle" | awk '
  function flush() { if (unit["Id"] != "" && unit["LoadState"] != "not-found") print unit["Id"], unit["LoadState"], unit["ActiveState"], unit["SubState"], unit["Description"]; split("", unit) }
  $0 == "" { flush(); next }
  { at = index($0, "="); unit[substr($0, 1, at - 1)] = substr($0, at + 1) }
  END { flush() }
'
printf '%s files\n' "$mark"
printf '%s\n' "$files" | awk '$1 ~ /\.service$/ { print $1 "\t" $2 }'
printf '%s\n' "$states" | awk '
  function flush() { if (unit["Id"] != "") print unit["Id"] "\t" unit["UnitFileState"]; split("", unit) }
  $0 == "" { flush(); next }
  { at = index($0, "="); unit[substr($0, 1, at - 1)] = substr($0, at + 1) }
  END { flush() }
'
printf '%s access\n' "$mark"
access_unit
printf '%s end\n' "$mark"
