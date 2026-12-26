# Сценарии журналов и терминала: откуда взять журнал, хватает ли прав, список
# файлов, слежение, которое не остаётся на сервере, и что работает в терминале. Идут
# от root в одноразовом контейнере через scripts/test-access.sh.
S=/scripts
failed=0
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s: %s\n' "$1" "$2"; failed=1; }
# expect NAME WANTED ACTUAL: сравнить ожидаемое с полученным
expect() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "wanted [$2], got [$3]"; fi; }
# source_of ARGS...: откуда взять журнал; user — от чьего имени
source_of() {
  if [ "${user:-root}" = root ]; then cat $S/journal_access.sh $S/log_source.sh | sh -s -- "$@"
  else cat $S/journal_access.sh $S/log_source.sh | su -s /bin/sh "$user" -c "sh -s -- $*"; fi
}
export JOURNAL_ROOT=/tmp/host

echo "1. the source of the system log"
mkdir -p /tmp/host/var/log
mv /usr/bin/logread /usr/bin/logread.kept 2>/dev/null; mv /sbin/logread /usr/bin/logread.kept 2>/dev/null
expect "a server without any log" none "$(source_of system)"
echo a > /tmp/host/var/log/syslog
expect "the file of syslogd" "readable /tmp/host/var/log/syslog" "$(source_of system)"
echo a > /tmp/host/var/log/messages; chmod 600 /tmp/host/var/log/messages
expect "messages come first" "readable /tmp/host/var/log/messages" "$(source_of system)"
expect "a file that is closed to this user" "denied /tmp/host/var/log/messages" "$(user=nobody source_of system)"
printf '#!/bin/sh\n[ $# -eq 0 ] || exit 1\necho line\n' > /usr/bin/logread; chmod 755 /usr/bin/logread
expect "the memory of BusyBox" "buffer whole" "$(source_of system)"
printf '#!/bin/sh\necho line\n' > /usr/bin/logread
expect "the memory of OpenWrt" "buffer lines" "$(source_of system)"
printf '#!/bin/sh\necho "No journal files were found"\n' > /usr/bin/journalctl; chmod 755 /usr/bin/journalctl
expect "journalctl without journald is not a journal" "buffer lines" "$(source_of system)"
mkdir -p /tmp/host/run/log/journal/abc; echo x > /tmp/host/run/log/journal/abc/system.journal
chmod 640 /tmp/host/run/log/journal/abc/system.journal
expect "root sees the whole journal" "journal full" "$(source_of system)"
expect "an ordinary user sees only the own records" "journal own" "$(user=nobody source_of system)"
chmod 644 /tmp/host/run/log/journal/abc/system.journal
expect "a user who can read it sees everything" "journal full" "$(user=nobody source_of system)"
rm /usr/bin/journalctl /usr/bin/logread

echo "2. a file"
mkdir -p /tmp/closed/inner; echo a > /tmp/closed/inner/a.log; chmod 700 /tmp/closed
echo a > "/tmp/my app.log"; chmod 644 "/tmp/my app.log"; mkfifo /tmp/pipe
expect "a file with a space" "readable /tmp/my app.log" "$(source_of file "/tmp/my app.log")"
expect "a folder is not a log" "other /tmp" "$(source_of file /tmp)"
expect "a pipe is not a log" "other /tmp/pipe" "$(source_of file /tmp/pipe)"
expect "a missing file" "missing /tmp/no/such.log" "$(source_of file /tmp/no/such.log)"
expect "a file in the root" "missing /no.log" "$(source_of file /no.log)"
expect "a closed folder hides its file" "denied /tmp/closed/inner/a.log" "$(user=nobody source_of file /tmp/closed/inner/a.log)"
expect "and also that there is none" "denied /tmp/closed/inner/no.log" "$(user=nobody source_of file /tmp/closed/inner/no.log)"

echo "3. files of logs"
L=/tmp/logs; export LOG_ROOT=$L
mkdir -p "$L/my app" $L/journal/abc $L/deep/1/2/3/4 $L/shut
for name in "my app/a b.log" old.log syslog.1 syslog.2.gz wtmp btmp.1 lastlog journal/abc/system.journal deep/1/2/3.log deep/1/2/3/4/5.log shut/s.log; do echo text > "$L/$name"; done
echo text > "$L/two
lines.log"
ln -s /nowhere "$L/broken.log"; ln -s "$L/old.log" "$L/link.log"
touch -t 202001010000 $L/old.log; chmod 600 $L/syslog.1; chmod 700 $L/shut
# files: пути из ответа через «|»
files() { awk -F '\t' '$1 == "file" { print $5 }' /tmp/out | sort | paste -s -d '|' -; }
sh $S/log_files.sh 100 > /tmp/out
expect "text logs only" "$L/deep/1/2/3.log|$L/link.log|$L/my app/a b.log|$L/old.log|$L/shut/s.log|$L/syslog.1" "$(files)"
expect "size, time and access" "5	$(stat -c %Y $L/old.log)	yes" "$(awk -F '\t' -v path=$L/old.log '$5 == path { print $2 "\t" $3 "\t" $4 }' /tmp/out)"
expect "the oldest is the last" "$L/link.log|$L/old.log" "$(tail -n 2 /tmp/out | cut -f 5 | sort | paste -s -d '|' -)"
expect "nothing is closed to root" 0 "$(grep -c '^closed$' /tmp/out)"
sh $S/log_files.sh 2 > /tmp/out
expect "the limit is told" "2 more" "$(grep -c '^file' /tmp/out) $(grep '^more$' /tmp/out)"
su -s /bin/sh nobody -c "LOG_ROOT=$L sh $S/log_files.sh 100" > /tmp/out
expect "a closed folder is told once" 1 "$(grep -c '^closed$' /tmp/out)"
expect "a closed file is listed and marked" no "$(awk -F '\t' -v path=$L/syslog.1 '$5 == path { print $4 }' /tmp/out)"
LOG_ROOT=/tmp/nowhere sh $S/log_files.sh 5 > /tmp/out 2>&1
expect "no folder" 3 "$?"

echo "4. following"
# follow WORK: запустить слежение, как загрузчик приложения; связь — канал /tmp/link
follow() {
  rm -f /tmp/link; mkfifo /tmp/link
  mark=MM work=$1 script=$(cat $S/log_follow.sh) sh -c 'eval "$script"' < /tmp/link > /tmp/out 2>&1 &
  running=$!
  exec 7> /tmp/link
  sleep 1
}
# readers WORD: сколько процессов с этим словом в командной строке
readers() { count=0; for file in /proc/[0-9]*/cmdline; do if tr '\0' ' ' < "$file" 2>/dev/null | grep -q -- "$1"; then case $file in /proc/$$/*) ;; *) count=$((count + 1)) ;; esac; fi; done; echo $count; }
seq 1 20 > /tmp/quiet.log
follow 'tail -n 2 -F -- /tmp/quiet.log'
expect "the last lines come after the mark" "MM start|19|20" "$(paste -s -d '|' /tmp/out)"
echo 21 >> /tmp/quiet.log; mv /tmp/quiet.log /tmp/quiet.old; echo new > /tmp/quiet.log
# tail из GNU замечает замену файла секунд через пять.
tries=0; while [ $tries -lt 24 ] && ! grep -qx new /tmp/out; do sleep 0.5; tries=$((tries + 1)); done
expect "new lines and the file after a rotation" "21|new" "$(grep -x '21\|new' /tmp/out | paste -s -d '|' -)"
expect "the reader works" yes "$([ "$(readers quiet.log)" -gt 0 ] && echo yes)"
exec 7>&-; wait $running
expect "the end of the link ends it at once" 0 "$(readers quiet.log)"
follow "trap '' TERM; tail -n 1 -F -- /tmp/quiet.log & sleep 98 & wait"
exec 7>&-; wait $running; sleep 0.2
expect "a reader that ignores the request is ended too" "0 0" "$(readers quiet.log) $(readers 'sleep 98')"
follow '(trap "" TERM; exec sleep 97) & exec sleep 96'
exec 7>&-; wait $running; sleep 2.5
expect "also when only its helper ignores it" "0 0" "$(readers 'sleep 97') $(readers 'sleep 96')"
follow 'echo last; echo trouble >&2; exit 3'
wait $running; code=$?
expect "a command that ended by itself" "3 MM start|last|trouble" "$code $(paste -s -d '|' /tmp/out)"
exec 7>&-

echo "5. a file inside a container"
rm -f /tmp/link; mkfifo /tmp/link
sh -c "$(cat $S/log_container_file.sh)" sh 1 /tmp/quiet.log < /tmp/link > /tmp/out 2>&1 &
running=$!
exec 7> /tmp/link; sleep 0.5
expect "its last line" new "$(cat /tmp/out)"
exec 7>&-; wait $running
expect "the reader does not stay in the container" 0 "$(readers quiet.log)"

if [ -e /etc/alpine-release ]; then
  echo "6. the memory of syslogd"
  mv /usr/bin/logread.kept /sbin/logread
  # has_buffer: что о буфере сообщает проверка возможностей сервера.
  has_buffer() { sh $S/capabilities.sh 2>/dev/null | sed -n 's/^logread[[:blank:]]//p'; }
  expect "without syslogd there is no buffer" false "$(has_buffer)"
  syslogd -C64; sleep 0.2
  expect "the buffer is found by the capabilities of the server" true "$(has_buffer)"
  for i in 1 2 3 4 5; do logger "line $i"; done; sleep 0.3
  follow "$(printf "set -- 2\n%s" "$(cat $S/log_buffer.sh)")"
  logger later; sleep 1.5
  expect "the last lines and the new one" "line 4|line 5|later" "$(sed -n 's/^.*root: //p' /tmp/out | paste -s -d '|' -)"
  exec 7>&-; wait $running; sleep 0.2
  expect "nothing is left" 0 "$(readers 'logread -F')"
fi

echo "7. what works in a terminal"
export PROC_DIR=/tmp/proc
# job: что ответил скрипт, начавший с процесса 300
job() { sed 's/^pid=\$\$/pid=300/' $S/terminal_job.sh | sh; }
# process PID NAME PARENT GROUP TTY FRONT: процесс поддельного /proc
process() { mkdir -p /tmp/proc/$1; echo "$1 ($2) S $3 $4 $4 $5 $6 0" > /tmp/proc/$1/stat; }
# connection NAME: сервер SSH, этот скрипт и оболочка терминала под ним
connection() {
  rm -rf /tmp/proc
  process 200 "$1" 1 200 0 -1; process 300 sh 200 300 0 -1; process 400 bash 200 400 34816 "${2:-400}"
}
expect "no /proc at all" unknown "$(job)"
connection sshd-session
expect "a shell that waits" idle "$(job)"
process 401 sleep 400 401 34816 400
expect "a program in the background or stopped is interrupted too" "running sleep" "$(job)"
printf 'Name:\tsleep\nSigIgn:\t0000000000000001\n' > /tmp/proc/401/status
expect "but not the one started with nohup" idle "$(job)"
printf 'Name:\tsleep\nSigIgn:\t0000000000001006\n' > /tmp/proc/401/status
expect "other ignored signals do not save it" "running sleep" "$(job)"
ln -s /bin/busybox /tmp/proc/400/exe
expect "a shell that leaves its background programs running" idle "$(job)"
echo "401 (vim) T 400 401 401 34816 400 0" > /tmp/proc/401/stat
expect "a stopped program is interrupted by every shell" "running vim" "$(job)"
connection sshd; process 500 top 1 500 34817 500
expect "a program in another terminal does not count" idle "$(job)"
connection sshd 401; process 401 vim 400 401 34816 401
expect "a program in front" "running vim" "$(job)"
connection sshd 401; process 401 'tmux: a) b' 400 401 34816 401
expect "a name with a bracket" "running tmux: a) b" "$(job)"
connection sshd 401; process 402 less 400 401 34816 401
expect "a pipeline whose first program has ended" "running less" "$(job)"
connection dropbear; process 400 htop 200 400 34816 400
expect "a program instead of the shell" "running htop" "$(job)"
connection sshd; process 500 bash 200 500 34817 500
expect "two terminals of one connection" unknown "$(job)"
connection login
expect "not a connection of SSH" unknown "$(job)"

exit $failed
