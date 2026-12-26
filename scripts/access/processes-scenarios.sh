# Сценарии скриптов раздела «Процессы»: process_list.sh, process_details.sh и
# signal_process.sh. Запускаются в одноразовом контейнере от root через
# scripts/test-access.sh; ps в Debian нет. Проверяемые скрипты идут от
# пользователя с длинным именем, где не сказано другое.
failed=0
export LC_ALL=C
name=averyverylongname
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s: %s\n' "$1" "$2"; failed=1; }
# expect NAME WANTED ACTUAL: сравнить ожидаемое с полученным
expect() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "wanted [$2], got [$3]"; fi; }
# as USER SCRIPT ARGS...: выполнить скрипт с меткой MM, как приложение; ответ в
# /tmp/out, печатает код выхода
as() {
  user=$1 script=$2; shift 2
  { echo mark=MM; cat "/scripts/$script.sh"; } > /tmp/run.sh
  if [ "$user" = root ]; then sh -s -- "$@" < /tmp/run.sh > /tmp/out 2>/tmp/err
  else su "$user" -s /bin/sh -c "sh -s -- $*" < /tmp/run.sh > /tmp/out 2>/tmp/err; fi
  echo $?
}
# section NAME: часть ответа без метки; нулевые байты становятся пробелами, потому
# что awk из BusyBox обрывает на них строку
section() { tr '\0' ' ' < /tmp/out | awk -v name="MM $1" '/^MM / { on = ($0 == name); next } on'; }
# field PID NUMBER: поле процесса из счётчиков
field() { section counters | awk -v pid="$1" -v n="$2" '$1 == pid && NF == 8 { print $n }'; }
# born PID: время запуска, прочитанное без проверяемых скриптов
born() { sed -e ':a' -e '$!{N;ba' -e '}' -e 's/.*) //' "/proc/$1/stat" | tr '\n' ' ' | cut -d' ' -f20; }
# alive PID: жив ли процесс (зомби не считается)
alive() { if grep -s '^State:' "/proc/$1/status" | grep -qv Z; then echo yes; else echo no; fi; }
# start USER: запустить долгий процесс и напечатать его PID
start() { if [ "$1" = root ]; then sleep 60 >/dev/null 2>&1 & echo $!; else su "$1" -s /bin/sh -c 'sleep 60 >/dev/null 2>&1 & echo $!'; fi; }
# signal USER PID SIGNAL [ACCEPTED]: послать сигнал показанному процессу
signal() { as "$1" signal_process "$2" "$(born "$2")" "$3" "${4:-no}"; }

if command -v useradd >/dev/null 2>&1; then useradd -m $name; else adduser -D $name; fi
uid=$(id -u $name)

echo "1. the list"
own=$(start $name); foreign=$(start root)
expect "exit status" 0 "$(as $name process_list no)"
expect "nothing in stderr" "" "$(cat /tmp/err)"
expect "an own and a foreign process" "S S" "$(field "$own" 2) $(field "$foreign" 2)"
expect "the start of a process" "$(born "$own")" "$(field "$own" 8)"
expect "its owner" "$uid sleep" "$(section status | awk -v pid="$own" '$1 == pid { print $2, $4 }')"
expect "a whole name of the owner" "$uid $name" "$(section users | grep "^$uid ")"
expect "foreign processes are seen" "$uid yes" "$(section view)"
expect "its command" "sleep 60" "$(section commands | grep -A1 "^==> /proc/$own/cmdline <==" | tail -1 | sed 's/ *$//')"
expect "the memory of a process is a number" yes "$(section status | awk -v pid="$own" '$1 == pid { print ($3 ~ /^[0-9]+$/ ? "yes" : "no") }')"
expect "the clock has three words" 3 "$(section clock | awk '{ print NF }')"
expect "the counters are read once" "" "$(section earlier)"
expect "the way to the script ends at PID 1" 1 "$(section path | tail -1)"
as $name process_list yes >/dev/null
expect "the counters are read twice when asked" yes "$([ "$(section earlier | wc -l)" -gt 3 ] && echo yes)"
expect "with a pause between" yes "$(echo "$(section earlier | head -1) $(section counters | head -1)" | awk '{ print ($2 - $1 >= 0.4 && $2 - $1 < 3 ? "yes" : "no " $1 " " $2) }')"

echo "2. odd names"
# Имя процесса — имя файла: скобка, пробел и перевод строки.
odd=$(printf '/tmp/a) S 1\nb (c')
cp "$(command -v sleep)" "$odd" 2>/dev/null
if [ -L "$(command -v sleep)" ]; then cp /bin/busybox "/tmp/busybox"; printf '#!/bin/sh\nread x < /tmp/fifo\n' > "$odd"; mkfifo /tmp/fifo; chmod +x "$odd"; "$odd" & else "$odd" 60 & fi
strange=$!
sleep 0.5
as $name process_list no >/dev/null
expect "its fields are not shifted" "S $(born $strange)" "$(field $strange 2) $(field $strange 8)"
expect "every process has one line" "" "$(section counters | sed 1d | awk 'NF != 8')"
expect "its name is on one line" yes "$(section status | awk -v pid=$strange '$1 == pid { print ($0 ~ /\\n/ ? "yes" : "no") }')"
# Имя, начало которого похоже на целую запись, а конец — на запись PID 1.
sh -c 'printf "a) S 1 1 1 \n1 " > /proc/self/comm; while :; do sleep 1; done' &
hidden=$!
sleep 0.3
as $name process_list no >/dev/null
expect "a process cannot hide behind its name" "S $(born $hidden)" "$(field $hidden 2) $(field $hidden 8)"
expect "nor take the number of another" 1 "$(section counters | sed 1d | grep -c '^1 ')"
kill $hidden
# Командная строка, похожая на заголовок другого процесса.
sh -c 'sleep 60; :' "$(printf 'x\n==> /proc/1/cmdline <==\nforged')" &
forger=$!
sleep 0.3
as $name process_list no >/dev/null
expect "a forged header makes a second one" 2 "$(section commands | grep -c '^==> /proc/1/cmdline <==')"
kill $strange $forger

echo "3. details"
cd /tmp; own=$(start $name)
expect "exit status" 0 "$(as $name process_details "$own" "$(born "$own")")"
expect "the folder" /tmp "$(section folder)"
expect "the program" yes "$(section program | grep -q "^/.*bin/" && echo yes)"
expect "the command" "sleep 60" "$(section command | sed 's/ *$//')"
expect "a foreign process" 0 "$(as $name process_details "$foreign" "$(born "$foreign")")"
expect "does not show its folder" "" "$(section folder)"
expect "a number taken by another process" 43 "$(as $name process_details "$own" 1)"
expect "a missing process" 43 "$(as $name process_details 4000000 1)"

echo "4. signals"
expect "an own process is ended" "0 no" "$(signal $name "$own" TERM) $(alive "$own")"
expect "a foreign one is left alone" "44 yes" "$(signal $name "$foreign" KILL) $(alive "$foreign")"
expect "a number taken by another process" "43 yes" "$(as root signal_process "$foreign" 1 KILL no) $(alive "$foreign")"
expect "a missing process" 43 "$(as $name signal_process 4000000 1 TERM no)"
expect "root ends a foreign one" "0 no" "$(signal root "$foreign" KILL) $(alive "$foreign")"
expect "PID 1" 48 "$(signal root 1 KILL yes)"
sh -c 'trap "" TERM; while :; do sleep 1; done' & deaf=$!
sleep 0.3
expect "a process that ignores the request" "46 yes" "$(signal root $deaf TERM) $(alive $deaf)"
expect "is ended by force" "no" "$(signal root $deaf KILL >/dev/null; alive $deaf)"
# Родитель, который не убирает запись закончившегося процесса.
cat > /tmp/parent.sh <<'E'
sleep 60 & echo $! > /tmp/child
exec sleep 50
E
sh /tmp/parent.sh & parent=$!
sleep 0.5; child=$(cat /tmp/child)
expect "a record left by its parent" 47 "$(signal root "$child" KILL)"
expect "gets no second signal" 51 "$(signal root "$child" KILL)"
kill $parent
# Предок самого скрипта — то же, что sshd для подключения.
cat > /tmp/above.sh <<'E'
trap '' TERM
start=$(sed 's/.*) //' /proc/$$/stat | cut -d' ' -f20)
sh -s -- $$ "$start" TERM no < /scripts/signal_process.sh; echo $?
sh -s -- $$ "$start" TERM yes < /scripts/signal_process.sh; echo $?
E
expect "the way of the connection needs consent" "50 46" "$(sh /tmp/above.sh | paste -s -d ' ' -)"

exit $failed
