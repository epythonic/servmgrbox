# От чего зависит, примет ли sshd ключи подключённого пользователя: часы, права
# на пути к файлу ключей, его группа. Выполняется от этого пользователя.
#
#   MARK
#
# Ответ делится на части строками «MARK, пробел, имя части»; MARK для каждого
# запуска придумывает приложение (script_output.rs):
#
#   clock       часы сервера, затем то же время по UTC;
#   user        номер пользователя, его имя, домашний каталог, как он записан,
#               и настоящий путь этого каталога;
#   connection  SSH_CONNECTION: адрес и порт клиента, адрес и порт сервера;
#   debian      yes, если sshd собран для Debian или Ubuntu: он прощает право
#               записи группе, в которой нет никого, кроме пользователя;
#   path        «владелец права группа путь» для файла ключей по настоящему
#               пути и каждого каталога над ним: до домашнего, а если файл
#               лежит в стороне — до корня. Так же проверяет путь сам sshd;
#   groups      «группа private» или «группа shared» для групп, которым на этом
#               пути разрешена запись. Личная — та, в которой есть пользователь
#               и нет никого другого; группа без записи о ней личной не считается.
#
# Скрипт сообщает только факты, а решает приложение (authorized_keys/verdict.rs).
# Ничего не меняет. Рассчитан на POSIX sh.
mark=$1
case $mark in '' | *[!A-Za-z0-9]*) echo "wrong mark" >&2; exit 64 ;; esac
part() { printf '%s %s\n' "$mark" "$1"; }

part clock
# У sshd свой часовой пояс — системный, а не выбранный в профиле пользователя.
unset TZ
date +%Y%m%d%H%M%S
date -u +%Y%m%d%H%M%S

part user
me=$(id -u)
name=$(id -un)
home=$(readlink -f -- "$HOME")
printf '%s\n' "$me" "$name" "$HOME" "$home"

part connection
echo "$SSH_CONNECTION"

part debian
if [ -e /etc/debian_version ]; then echo yes; else echo no; fi

part path
# Файла может ещё не быть: тогда важны каталоги, в которых он появится.
at=$home/.ssh/authorized_keys
[ -e "$at" ] || at=$home/.ssh
[ -e "$at" ] || at=$home
at=$(readlink -f -- "$at")
shared=
while [ -n "$at" ]; do
  if line=$(stat -c '%u %a %g' -- "$at" 2>/dev/null); then
    printf '%s %s\n' "$line" "$at"
    group=${line##* }
    mode=${line#* }
    mode=${mode%% *}
    # Вторая цифра с конца — права группы.
    case $mode in
      *[2367]?) case " $shared " in *" $group "*) ;; *) shared="$shared $group" ;; esac ;;
    esac
  fi
  case $at in "$home" | /) break ;; esac
  at=${at%/*}
  at=${at:-/}
done

part groups
# table NAME: учётные записи или группы, в том числе из каталога LDAP
table() { getent "$1" 2>/dev/null || cat "/etc/$1"; }
for group in $shared; do
  members=$(
    table passwd | awk -F: -v group="$group" '$4 == group { print $3 }'
    # Пользователь, названный один, — это он сам; любой другой список чужой.
    table group | awk -F: -v group="$group" -v name="$name" -v me="$me" \
      '$3 == group { print "exists"; if ($4 == name) print me; else if ($4 != "") print "other" }'
  )
  case $(printf '%s\n' "$members" | sort -u | paste -s -d ' ' -) in
    "$me exists") echo "$group private" ;;
    *) echo "$group shared" ;;
  esac
done
exit 0
