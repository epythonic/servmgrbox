# Чем закрыт или открыт вход у каждой учётной записи. Выполняется от root.
#
#   MARK
#
# Ответ делится на части строками «MARK, пробел, имя части» (script_output.rs):
#
#   passwords  «слово срок имя»: срок — день от 1970 года, после которого
#              запись закрыта, или «-»;
#   today      сегодняшний день в том же счёте;
#   pam        yes, no или unknown: спрашивает ли sshd модули PAM.
#
# Слова о пароле:
#   set     хеш есть, пароль подходит;
#   locked  перед хешем или «*» стоит «!»: вход по паролю закрыт блокировкой;
#   bare    одни «!»: пароль не задавали;
#   none    «*» или другое поле, которому не равен ни один пароль;
#   empty   поле пустое: войти можно без пароля.
#
# Хеши наружу не выходят. Ничего не меняет. Рассчитан на POSIX sh, BusyBox и GNU.
mark=$1
# part NAME: начать часть ответа
part() { printf '%s %s\n' "$mark" "$1"; }
PATH=$PATH:/usr/sbin:/usr/local/sbin:/sbin
# base FILE: база целиком, вместе с сетевыми записями
base() { if command -v getent >/dev/null 2>&1; then getent "$1"; else cat "/etc/$1"; fi; }

part passwords
# Запись без строки в shadow хранит пароль прямо в passwd; «x» там значит
# «смотри в shadow», и сказать о ней нечего.
# getent из musl базы shadow не знает и молчит.
shadow=$(getent shadow 2>/dev/null)
{ if [ -n "$shadow" ]; then printf '%s\n' "$shadow"; else cat /etc/shadow; fi
  echo =
  base passwd; } 2>/dev/null | awk -F: '
  function word(field) {
    if (field == "") return "empty"
    if (field ~ /^!+$/) return "bare"
    if (field ~ /^!/) return "locked"
    if (field ~ /^[$_]/ || field ~ /^[.\/0-9A-Za-z]+$/ && length(field) == 13) return "set"
    return "none"
  }
  $0 == "=" { shadow = 1; next }
  $1 in seen { next }
  !shadow { seen[$1] = 1; print word($2), ($8 == "" ? "-" : $8), $1; next }
  $2 != "x" { print word($2), "-", $1 }'
part today
echo $(($(date +%s) / 86400))
part pam
if ! command -v sshd >/dev/null 2>&1; then echo unknown
elif settings=$(sshd -T 2>/dev/null); then
  # Программа, собранная без PAM, этого слова не печатает.
  if printf '%s\n' "$settings" | grep -iq '^usepam yes'; then echo yes; else echo no; fi
else echo unknown
fi
exit 0
