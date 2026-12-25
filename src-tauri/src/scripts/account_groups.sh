# Замена списка дополнительных групп пользователя со сверкой прежнего списка.
#
#   NAME EXPECTED NEW    списки через запятую; пустая строка — ни одной группы
#
# Основная группа в списках не участвует: она и так есть, поэтому в NEW она
# пропускается. Запись может быть сетевой (LDAP, SSSD), если её видно через
# getent: в локальные группы такие пользователи добавляются. С usermod список меняется одним
# вызовом, на BusyBox группы добавляются и убираются по одной: сначала
# добавляются, чтобы сбой посередине не отнял нужную группу.
#
# Коды выхода: 0 готово, состав прочитан заново и совпал; 10 состав не тот, что
# был показан; 11 такого пользователя нет; 12 отказ, ничего не изменено
# (stdout: «refused ПРИЧИНА ЦЕЛЬ», stderr — ответ программы); 13 изменено частично (stdout: что стало, stderr: причина).
# Скрипт рассчитан на root, POSIX sh, BusyBox и GNU coreutils.
PATH=$PATH:/usr/sbin:/sbin
# В имени группы бывают пробелы, поэтому списки делятся только по строкам.
IFS='
'
set -f
name=$1

# refuse REASON TARGET [MESSAGE]: отказаться, ничего не изменив
refuse() {
  printf 'refused %s %s\n' "$1" "$2"
  [ -z "$3" ] || printf '%s\n' "$3" >&2
  exit 12
}

# all_groups: все группы сервера
all_groups() {
  if command -v getent >/dev/null 2>&1; then getent group; else cat /etc/group; fi
}

# account: строка учётной записи; пусто, если её нет
account() {
  if command -v getent >/dev/null 2>&1; then getent passwd "$name"; else cat /etc/passwd; fi |
    NAME=$name awk -F: '$1 == ENVIRON["NAME"] { print; exit }'
}

# normal LIST: список через запятую в виде отсортированных строк без повторов
normal() { printf '%s\n' "$1" | tr ',' '\n' | sed '/^$/d' | sort -u; }

# current: дополнительные группы пользователя, по одной в строке
current() {
  all_groups | NAME=$name GID=$gid awk -F: '
    $3 != ENVIRON["GID"] { n = split($4, m, ","); for (i = 1; i <= n; i++) if (m[i] == ENVIRON["NAME"]) { print $1; break } }' | sort -u
}

# has LIST ITEM: есть ли строка ITEM в списке строк
has() { printf '%s\n' "$1" | grep -Fxq -- "$2"; }

gid=$(account | cut -d: -f4)
if [ -z "$gid" ]; then
  exit 11
fi
expected=$(normal "$2")
primary=$(all_groups | GID=$gid awk -F: '$3 == ENVIRON["GID"] { print $1 }')
wanted=$(normal "$3" | grep -Fxv -- "$primary")
before=$(current)
if [ "$before" != "$expected" ]; then
  exit 10
fi
known=$(all_groups | cut -d: -f1)
for group in $wanted; do
  has "$known" "$group" || refuse groupMissing "$group"
done

message=
if command -v usermod >/dev/null 2>&1; then
  message=$(usermod -G "$(printf '%s\n' "$wanted" | paste -s -d , -)" "$name" 2>&1)
elif command -v addgroup >/dev/null 2>&1 && command -v delgroup >/dev/null 2>&1; then
  failed=
  for group in $wanted; do
    has "$before" "$group" || message=$(addgroup "$name" "$group" 2>&1) || { failed=yes; break; }
  done
  if [ -z "$failed" ]; then
    for group in $before; do
      has "$wanted" "$group" || message=$(delgroup "$name" "$group" 2>&1) || break
    done
  fi
else
  refuse toolMissing usermod
fi

after=$(current)
[ "$after" != "$wanted" ] || exit 0
[ "$after" != "$before" ] || refuse rejected "$name" "$message"
printf '%s\n' "$after" | paste -s -d , -
[ -z "$message" ] || printf '%s\n' "$message" >&2
exit 13
