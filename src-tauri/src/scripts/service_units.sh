# Все службы systemd: сначала упавшие, затем остальные в порядке systemctl.
#
#   MARK
#
# Перед этим текстом стоит service_access.sh. MARK — случайное слово из букв
# и цифр: им начинаются строки, которые делят вывод на части, и текст systemd
# подделать их не может.
#
#   MARK units    строки `systemctl list-units` без знаков в начале
#   MARK files    строки `systemctl list-unit-files`: файл и его состояние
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
command -v systemctl >/dev/null 2>&1 && [ -d "${SYSTEMD_RUN_DIR:-/run/systemd/system}" ] || exit 0
units=$(LC_ALL=C systemctl list-units --type=service --all --plain --no-legend --no-pager) || exit $?
files=$(LC_ALL=C systemctl list-unit-files --type=service --no-legend --no-pager) || exit $?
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
printf '%s files\n' "$mark"
printf '%s\n' "$files" | awk '$1 ~ /\.service$/ { print $1 "\t" $2 }'
printf '%s access\n' "$mark"
access_unit
printf '%s end\n' "$mark"
