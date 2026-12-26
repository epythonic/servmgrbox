# Сценарии outdated_programs.sh: программы, чьи файлы заменили на диске. Идут от
# root в одноразовом контейнере через scripts/test-access.sh.
S=/scripts
failed=0
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s: %s\n' "$1" "$2"; failed=1; }
# expect NAME WANTED ACTUAL: сравнить ожидаемое с полученным
expect() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "wanted [$2], got [$3]"; fi; }
# section NAME: часть ответа
section() { awk -v name="MM $1" '/^MM / { on = ($0 == name); next } on' /tmp/out; }
# programs: имя и файл каждой найденной программы через «;»
programs() { section programs | cut -f 3,4 | tr '\t' ' ' | sort | paste -s -d ';' -; }
# program PATH: положить сюда программу, которая умеет только ждать. Имена начинаются с
# busybox: под другим BusyBox себя не узнаёт
program() {
  if [ -e /bin/busybox ]; then cp /bin/busybox "$1"; else cp /bin/sleep "$1"; fi
}
# start PATH: запустить её
start() { if [ -e /bin/busybox ]; then "$1" sleep 60 & else "$1" 60 & fi; }

echo "1. real processes"
program /usr/bin/busybox-old; program "/opt/busybox spaced"; program /tmp/busybox-tmp
start /usr/bin/busybox-old; first=$!
start "/opt/busybox spaced"; start /tmp/busybox-tmp
sleep 1
sh $S/outdated_programs.sh MM > /tmp/out
expect "nothing is outdated yet" "" "$(programs)"
program /usr/bin/busybox-new; mv /usr/bin/busybox-new /usr/bin/busybox-old
rm "/opt/busybox spaced" /tmp/busybox-tmp
start /usr/bin/busybox-old
sh $S/outdated_programs.sh MM > /tmp/out
expect "a replaced file and a removed one, but not a temporary one" "busybox spaced /opt/busybox spaced;busybox-old /usr/bin/busybox-old" "$(programs)"
expect "only the process started before" "$first" "$(section programs | awk -F '\t' '$3 == "busybox-old" { print $1 }')"
expect "everything was read" 0 "$(section unread)"
expect "the answer is whole" "MM end" "$(tail -n 1 /tmp/out)"
su -s /bin/sh nobody -c "sh $S/outdated_programs.sh MM" > /tmp/out
expect "an ordinary user does not see them" "" "$(programs)"
expect "and it is told" yes "$([ "$(section unread)" -ge 3 ] && echo yes)"

echo "2. other signs of a deleted file"
P=/tmp/proc
# process PID SPACE GROUP NAME: процесс поддельного /proc; участки памяти — на stdin
process() {
  mkdir -p "$P/$1/ns"
  ln -s "$2" "$P/$1/ns/pid"
  printf '0::%s\n' "$3" > "$P/$1/cgroup"
  printf '%s\n' "$4" > "$P/$1/comm"
  cat > "$P/$1/maps"
}
process self 'pid:[1]' / self < /dev/null
process 10 'pid:[1]' /system.slice/web.service web <<'MAPS'
aaaa0000-aaaa1000 r-xp 00000000 fd:00 11                     /usr/sbin/web
ffff0000-ffff1000 r-xp 00000000 fd:00 12                     /usr/lib/libssl.so.3 (deleted)
ffff1000-ffff2000 rw-p 00001000 fd:00 12                     /usr/lib/libssl.so.3 (deleted)
ffff3000-ffff4000 r-xp 00000000 fd:00 12                     /usr/lib/libssl.so.3 (deleted)
MAPS
process 11 'pid:[1]' /system.slice/cache.service cache <<'MAPS'
ffff0000-ffff1000 rw-s 00000000 00:01 1                      /dev/zero (deleted)
ffff0000-ffff1000 r-xp 00000000 00:01 2                      /memfd:jit (deleted)
ffff0000-ffff1000 rwxs 00000000 00:01 3                      /SYSV00000000 (deleted)
ffff0000-ffff1000 r--p 00000000 fd:00 4                      /usr/share/locale.mo (deleted)
MAPS
process 12 'pid:[2]' / inside <<'MAPS'
ffff0000-ffff1000 r-xp 00000000 fd:00 12                     /usr/lib/libssl.so.3 (deleted)
MAPS
FAKE_PROC=$P sh $S/outdated_programs.sh MM > /tmp/out
expect "one line for a file, no data and no containers" "10	/system.slice/web.service	web	/usr/lib/libssl.so.3" "$(section programs)"

exit $failed
