# Создание учётной записи. Всё проверяется до начала: отказ значит, что записи
# на сервере нет.
#
#   NAME HOME SHELL GROUPS ACCESS
#
# Пустой HOME — обычное место домашних каталогов, пустой SHELL — оболочка по
# умолчанию, GROUPS — имена через запятую. ACCESS: `key` — вход только по
# ключу; `password` — пароль поставит account_change.sh следующим шагом.
#
# Коды выхода: 0 создан (stdout: UID); 12 отказ, ничего не изменено (stdout:
# «refused ПРИЧИНА ЦЕЛЬ», stderr — ответ программы); 13 создан, но чего-то не
# хватает (stdout: UID, затем «missing groups|home|access»; stderr — ответы).
# Скрипт рассчитан на root, POSIX sh, BusyBox и GNU.
PATH=$PATH:/usr/sbin:/sbin
IFS='
'
set -f
name=$1
home=$2
shell=$3
groups=$(printf '%s\n' "$4" | tr ',' '\n' | sed '/^$/d' | sort -u)
access=$5

# has COMMAND: есть ли такая программа
has() { command -v "$1" >/dev/null 2>&1; }
# refuse REASON TARGET [MESSAGE]: отказаться, ничего не изменив
refuse() {
  printf 'refused %s %s\n' "$1" "$2"
  [ -z "$3" ] || printf '%s\n' "$3" >&2
  exit 12
}
# base FILE: база целиком, вместе с сетевыми записями
base() { if has getent; then getent "$1"; else cat "/etc/$1"; fi; }
# taken FILE ITEM: есть ли такое имя в базе
taken() { base "$1" | cut -d: -f1 | grep -Fxq -- "$2"; }
# entry: строка этой записи из местного файла; пусто, если её нет
entry() { NAME=$name awk -F: '$1 == ENVIRON["NAME"] { print; exit }' /etc/passwd; }

! taken passwd "$name" || refuse nameTaken "$name"
# Вместе с записью создаётся группа с тем же именем.
! taken group "$name" || refuse groupNameTaken "$name"
for group in $groups; do taken group "$group" || refuse groupMissing "$group"; done
if [ -n "$shell" ]; then
  case $shell in /*[!/]) ;; *) refuse badShell "$shell" ;; esac
  { [ -f "$shell" ] && [ -x "$shell" ]; } || refuse shellMissing "$shell"
fi
if [ -z "$home" ]; then
  home=$(useradd -D 2>/dev/null | sed -n 's/^HOME=//p')
  home=${home:-/home}/$name
fi
case $home in
  */../*|*/..|*/./*|*/.|*//*|*:*) refuse badHome "$home" ;;
  /*[!/]) ;;
  *) refuse badHome "$home" ;;
esac
# Чужой каталог adduser из BusyBox отдал бы новому пользователю, а useradd
# оставил бы прежнему владельцу.
if [ -e "$home" ] || [ -L "$home" ]; then refuse homeExists "$home"; fi
[ -d "${home%/*}/" ] || refuse homeParentMissing "${home%/*}"

if has useradd; then
  set -- -m -d "$home"
  [ -z "$shell" ] || set -- "$@" -s "$shell"
  message=$(useradd "$@" -- "$name" 2>&1)
elif has adduser && has addgroup; then
  set -- -D -h "$home"
  [ -z "$shell" ] || set -- "$@" -s "$shell"
  message=$(adduser "$@" -- "$name" 2>&1)
else
  refuse toolMissing "useradd"
fi
line=$(entry)
[ -n "$line" ] || refuse rejected "$name" "$message"
uid=$(printf '%s\n' "$line" | cut -d: -f3)
gid=$(printf '%s\n' "$line" | cut -d: -f4)
printf '%s\n' "$uid"

partial=
# lacks WHAT MESSAGE: запись есть, а этого не хватает
lacks() { partial=yes; printf 'missing %s\n' "$1"; [ -z "$2" ] || printf '%s\n' "$2" >&2; }
message=
for group in $groups; do
  if has usermod; then reply=$(usermod -a -G "$group" "$name" 2>&1) || message=$reply
  else reply=$(addgroup "$name" "$group" 2>&1) || message=$reply
  fi
done
for group in $groups; do
  base group | NAME=$name GROUP=$group GID=$gid awk -F: '
    $1 == ENVIRON["GROUP"] {
      if ($3 == ENVIRON["GID"]) found = 1
      n = split($4, m, ","); for (i = 1; i <= n; i++) if (m[i] == ENVIRON["NAME"]) found = 1
    }
    END { exit !found }' || { lacks groups "${message:-$group}"; break; }
done
[ "$(stat -c %u -- "$home" 2>/dev/null)" = "$uid" ] || lacks home "$home"
if [ "$access" = key ]; then
  # «!», с которым запись создана, sshd без PAM считает блокировкой.
  message=$(printf '%s:*\n' "$name" | chpasswd -e 2>&1) || lacks access "$message"
fi
[ -z "$partial" ] || exit 13
exit 0
