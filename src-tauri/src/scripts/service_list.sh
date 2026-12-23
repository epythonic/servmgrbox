# Страница служб systemd: сначала упавшие, затем остальные по алфавиту.
#
#   OFFSET LIMIT
#
# Печатает строки `systemctl list-units` без знаков в начале и на одну больше
# LIMIT: по ней видно, что есть продолжение. Службы, которой на сервере нет, а
# только упомянута в чужих настройках, в списке не будет, если она не упала.
#
# Коды выхода: 0, в том числе если сервер работает без systemd (список пуст);
# 64 неверные аргументы; остальное — код systemctl, причина в stderr.
# Ничего не меняет. Скрипт рассчитан на POSIX sh.
offset=$1
limit=$2
case "$offset:$limit" in *[!0-9:]*|:*|*:) echo 'Invalid page bounds' >&2; exit 64 ;; esac
command -v systemctl >/dev/null 2>&1 && [ -d "${SYSTEMD_RUN_DIR:-/run/systemd/system}" ] || exit 0
units=$(LC_ALL=C systemctl list-units --type=service --all --plain --no-legend --no-pager) || exit $?
# Отбор идёт до деления на страницы, иначе страница с пропущенной строкой
# казалась бы последней. Знак состояния снимается и здесь: --plain мог его
# оставить.
printf '%s\n' "$units" | awk '
  { sub(/^ +/, "") }
  $1 !~ /\.service$/ { sub(/^[^ ]+ +/, "") }
  $1 !~ /\.service$/ { next }
  $3 == "failed" { print; next }
  $2 != "not-found" { rest = rest $0 "\n" }
  END { printf "%s", rest }
' | sed -n "$((offset + 1)),$((offset + limit + 1))p"
