#!/bin/sh
# Сценарии для replace_file.sh на сервере без /proc. Контейнер запускается с
# правом монтировать и закрывает /proc пустой файловой системой: без /proc
# скрипт не может закрепить открытый файл и пишет в тот же файл только там,
# где подменить его некому.

mount -t tmpfs tmpfs /proc || { echo "could not hide /proc"; exit 1; }
. /helpers/common.sh
S=/scripts/replace_file.sh

echo "1. /proc is really gone"
expect "no entries" 0 "$(ls /proc | wc -l | tr -d ' ')"

echo "2. replacing whole still works"
d=$W/n2; mkdir $d; echo old >$d/f; stage $d; fill new
out=$(sh $S $d/f $up any size:4 auto); rc=$?
expect "exit status" 0 $rc
expect "atomic replace" replaced "$out"
expect "content" new "$(cat $d/f)"

echo "3. writing in place in a directory only the user controls"
d=$W/n3; mkdir $d; echo old >$d/a; ln $d/a $d/b; stage $d; fill new
out=$(sh $S $d/a $up any size:4 auto); rc=$?
expect "exit status" 0 $rc
expect "written in place" inplace "$out"
expect "second name sees new content" new "$(cat $d/b)"

echo "4. writing in place in another user's directory is refused"
d=$W/n4; mkdir $d; chown owner1 $d; echo old >$d/a; ln $d/a $d/b; stage $d; fill new
err=$(sh $S $d/a $up any size:4 auto 2>&1 >/dev/null); rc=$?
expect "exit status" 16 $rc
expect "explains why" yes "$(printf '%s' "$err" | grep -q 'without /proc' && echo yes || echo no)"
expect "content kept" old "$(cat $d/a)"
expect "no leftovers" 0 "$(leftovers $d)"

echo "5. writing in place in a group-writable directory is refused"
d=$W/n5; mkdir $d; chmod 775 $d; echo old >$d/a; ln $d/a $d/b; stage $d; fill new
sh $S $d/a $up any size:4 auto >/dev/null 2>&1; rc=$?
expect "exit status" 16 $rc
expect "content kept" old "$(cat $d/a)"

exit $failed
