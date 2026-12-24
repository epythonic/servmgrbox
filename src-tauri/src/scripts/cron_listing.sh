# Часы сервера, программа cron и, если попросят, работает ли она и системные
# файлы cron.
#
#   MARK [files]
#
# Без `files` ответ кончается программой: для записи хватает её.
#
# Ответ делится на части строками «MARK, пробел, имя части»; MARK для каждого
# запуска придумывает приложение (script_output.rs):
#
#   clock           часы со смещением пояса;
#   program         debian, cronie, busybox или other: от этого зависит, как
#                   понимаются расписания и какие файлы программа пропустит;
#   daemon          running, absent или hidden, если чужие процессы не видны;
#   file N F PATH   текст файла; F — что в нём насторожит cron, через запятую:
#                   owner     владелец не root,
#                   linkowner владелец самой ссылки не root,
#                   writable  писать может группа или любой,
#                   exec      файл исполняемый,
#                   links     у файла есть другие имена,
#                   nonewline последняя строка без перевода строки,
#                   crN       строка N пуста, но в ней есть возврат каретки,
#                   cut       показано только начало,
#                   или `-`, если ничего;
#   unread PATH     прочитать нельзя;
#   missing         пользователи из этих файлов, которых на сервере нет.
#
# Скрипт сообщает о файлах только факты, а решает приложение
# (cron_jobs/system_files.rs). Ничего не меняет. Рассчитан на POSIX sh.
mark=$1
want=$2
limit=262144
part() { printf '%s %s\n' "$mark" "$1"; }

part clock
date +%Y-%m-%dT%H:%M:%S%z

part program
# Ссылка на busybox ненадёжна: в разных сборках она ведёт через посредника.
case $(LC_ALL=C crontab --help </dev/null 2>&1) in
  *BusyBox*) echo busybox ;;
  *)
    # Cronie бывает и в Debian, поэтому сначала спрашивается программа.
    case $(LC_ALL=C crontab -V </dev/null 2>&1) in
      *cronie*) echo cronie ;;
      *) if [ -e /etc/debian_version ] && [ -x /usr/sbin/cron ]; then echo debian; else echo other; fi ;;
    esac ;;
esac

[ "$want" = files ] || exit 0

part daemon
# Программа из контейнера на этом же сервере видна среди процессов, но задач
# сервера не исполняет; у неё в NSpid больше одного номера.
own() {
  while read -r key _ nested; do
    [ "$key" = NSpid: ] && { [ -z "$nested" ]; return; }
  done <"$1"
  return 0
}
daemon=hidden
{ read -r name </proc/1/comm; } 2>/dev/null && daemon=absent
for comm in /proc/[0-9]*/comm; do
  { read -r name <"$comm"; } 2>/dev/null || continue
  case $name in
    cron | crond) if own "${comm%comm}status" 2>/dev/null; then daemon=running; break; fi ;;
  esac
done
echo "$daemon"

number=0
dir=/etc/cron.d
if [ -d "$dir" ] && ! { [ -r "$dir" ] && [ -x "$dir" ]; }; then part "unread $dir"; fi
for file in /etc/crontab /etc/cron.d/*; do
  [ -f "$file" ] || continue
  shown=$(printf '%s' "$file" | tr '\n' '?')
  if ! [ -r "$file" ]; then part "unread $shown"; continue; fi
  read -r mode links owner _ <<LS
$(ls -ldnL "$file" 2>/dev/null)
LS
  read -r _ _ link_owner _ <<LS
$(ls -ldn "$file" 2>/dev/null)
LS
  facts=
  [ "$owner" = 0 ] || facts=$facts,owner
  [ "$link_owner" = 0 ] || facts=$facts,linkowner
  case $mode in ?????w* | ????????w*) facts=$facts,writable ;; esac
  case $mode in -*x*) facts=$facts,exec ;; esac
  [ "$links" = 1 ] || facts=$facts,links
  [ -z "$(tail -c 1 "$file" 2>/dev/null)" ] || facts=$facts,nonewline
  [ -z "$(tail -c +$((limit + 1)) "$file" 2>/dev/null | head -c 1 | tr '\0\n' 'xx')" ] || facts=$facts,cut
  # Построчно возврат каретки до приложения не доходит, а cron на нём спотыкается.
  empty=$(awk '/^[ \t]*\r/ { print NR; exit }' "$file" 2>/dev/null)
  [ -z "$empty" ] || facts=$facts,cr$empty
  facts=${facts#,}
  number=$((number + 1))
  part "file $number ${facts:--} $shown"
  head -c "$limit" "$file" 2>/dev/null
  # Метка следующей части должна начать строку.
  echo
done

command -v id >/dev/null 2>&1 || exit 0
part missing
# Имя пользователя — шестое слово, а после сокращения на @ — второе. Слово из
# строки, которая не задача, никому не помешает: его не спросят.
for file in /etc/crontab /etc/cron.d/*; do
  [ -f "$file" ] && [ -r "$file" ] || continue
  head -c "$limit" "$file" 2>/dev/null | awk '/^[ \t]*#/ { next } { print ($1 ~ /^@/) ? $2 : $6 }'
done | sort -u | while read -r name; do
  case $name in '' | -* | *[!A-Za-z0-9_.-]*) continue ;; esac
  id -u "$name" >/dev/null 2>&1 || printf '%s\n' "$name"
done
exit 0
