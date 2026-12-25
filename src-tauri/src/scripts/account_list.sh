# Учётные записи и группы сервера, какими их видит любой пользователь.
#
#   MARK
#
# Ответ делится на части строками «MARK, пробел, имя части» (script_output.rs):
#
#   passwd   записи, включая сетевые, если они видны через getent;
#   local    имена из /etc/passwd: остальные записи — сетевые;
#   group    группы;
#   localGroup  имена из /etc/group;
#   limits   «UID_MIN число» и такие же строки UID_MAX, GID_MIN, GID_MAX;
#   shells   оболочки из /etc/shells, программа которых есть;
#   missing  оболочки записей, программы которых нет;
#   logins   вывод lastlog или lastlog2; без журнала части нет;
#   active   имя, UID и группы пользователя соединения;
#   tools    «shell» — есть чем сменить оболочку.
#
# Ничего не меняет и не требует root. Рассчитан на POSIX sh, BusyBox и GNU.
mark=$1
# part NAME: начать часть ответа
part() { printf '%s %s\n' "$mark" "$1"; }
PATH=$PATH:/usr/sbin:/sbin
# has COMMAND: есть ли такая программа
has() { command -v "$1" >/dev/null 2>&1; }
# base NAME: база записей или групп целиком
base() { if has getent; then getent "$1"; else cat "/etc/$1"; fi; }

part passwd
base passwd || exit 69
part local
cut -d: -f1 /etc/passwd 2>/dev/null
part localGroup
cut -d: -f1 /etc/group 2>/dev/null
part group
base group
part limits
awk '$1 ~ /^[UG]ID_(MIN|MAX)$/ { print $1, $2 }' /etc/login.defs 2>/dev/null
part shells
while IFS= read -r shell; do
  case $shell in /*) [ ! -f "$shell" ] || [ ! -x "$shell" ] || printf '%s\n' "$shell" ;; esac
done 2>/dev/null </etc/shells
part missing
# Пустое поле означает /bin/sh: такая запись входит.
base passwd | cut -d: -f7 | sort -u | while IFS= read -r shell; do
  [ -z "$shell" ] || { [ -f "$shell" ] && [ -x "$shell" ]; } || printf '%s\n' "$shell"
done
# Без файла журнала программа не печатает даже заголовка: это «журнала нет», а
# не «никто не входил».
log=
if has lastlog; then log=$(LC_ALL=C lastlog 2>/dev/null)
elif has lastlog2; then log=$(LC_ALL=C lastlog2 2>/dev/null)
fi
if [ -n "$log" ]; then part logins; printf '%s\n' "$log"; fi
part active
id -un
id -u
# `id -Gn` отвечает ошибкой, если группу сеанса уже удалили; имена остальных
# групп она всё равно печатает.
id -Gn 2>/dev/null
part tools
if has usermod || has chsh; then echo shell; fi
exit 0
