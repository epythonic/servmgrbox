#!/bin/sh
# Проверка самого помощника race.sh: подмена срабатывает ровно перед
# заданным вызовом программы и не мешает ей выполниться.

. /helpers/race.sh
failed=0
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s: %s\n' "$1" "$2"; failed=1; }
expect() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "wanted [$2], got [$3]"; fi; }

echo "1. a file is swapped right before the second stat"
mkdir -p /work/r1; echo first >/work/r1/f; echo other >/work/r1/other
race_before stat 2 'ln -sf /work/r1/other /work/r1/f'
one=$(PATH=$RACE_BIN:$PATH sh -c 'stat -c %F /work/r1/f')
expect "first call sees the file" "regular file" "$one"
expect "not fired yet" no "$(race_fired && echo yes || echo no)"
two=$(PATH=$RACE_BIN:$PATH sh -c 'stat -c %F /work/r1/f')
expect "second call sees the swap" "symbolic link" "$two"
expect "fired" yes "$(race_fired && echo yes || echo no)"
race_reset
expect "reset removes the wrapper" no "$([ -e $RACE_BIN/stat ] && echo yes || echo no)"

exit $failed
