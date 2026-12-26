# Сценарии скриптов раздела «Место на диске»: file_systems.sh, disk_measure.sh и
# disk_held_files.sh. Запускаются в одноразовом контейнере от root через
# scripts/test-access.sh. Контейнеру разрешено подключать файловые системы:
# повторно подключённая папка — один из случаев. Молчащий сетевой диск здесь
# заменён программой df, которая его ждёт: настоящему нужна сеть и установка.
failed=0
export LC_ALL=C
mark=MM
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s: %s\n' "$1" "$2"; failed=1; }
# expect NAME WANTED ACTUAL: сравнить ожидаемое с полученным
expect() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "wanted [$2], got [$3]"; fi; }
# systems: ответ file_systems.sh, как его получает приложение, в /tmp/fs
systems() { { echo patience=1; cat /scripts/file_systems.sh; } | sh -s > /tmp/fs 2>/tmp/err; }
# device PLACE: устройство места подключения
device() { place=$1 awk -F '\t' '$1 == "mount" && $6 == ENVIRON["place"] { print $2 }' /tmp/fs; }
# measure USER FOLDER [FLOOR [LIMIT]]: измерить папку, как приложение; ответ в
# /tmp/out. Ввод остаётся открытым, пока скрипт работает: его держит fd 9
unusual=/.//.//././.
measure() {
  work=$(printf '%s\n%s\n%s\n%s' "$2" "${2%/}$unusual" "${3:-1024}" "${4:-60}")
  export work mark
  script="$(cat /scripts/disk_measure.sh /scripts/disk_held_files.sh)"; export script
  if [ "$1" = root ]; then sh -c 'eval "$script"' <&9 > /tmp/out 2>/tmp/err
  else su "$1" -s /bin/sh -c 'eval "$script"' <&9 > /tmp/out 2>/tmp/err; fi
}
# section NAME: часть ответа без метки и пустых строк
section() { awk -v name="MM $1" '/^MM / { on = ($0 == name); next } on && $0 != ""' /tmp/out; }
# size PATH: килобайт у записи с этим путём внутри измеренной папки
size() { section entries | wanted="${folder%/}$unusual$1" awk -F '\t' '$2 == "whole" && $3 == ENVIRON["wanted"] { print $1 }'; }
# deep PATH: то же внутри /t/deep, которая подключена ещё и как «again [1]*».
# BusyBox считает её один раз, но показывает там, где встретил первой
deep() { found=$(size "$1/deep$2"); if [ -n "$found" ] || [ -n "$excludes" ]; then echo "$found"; else size "$1/again [1]*$2"; fi; }
# near WANTED ACTUAL: «yes», если размеры отличаются не больше чем на 64 КБ
near() { awk -v a="$1" -v b="${2:-0}" 'BEGIN { print (a - b <= 64 && b - a <= 64 ? "yes" : "no: " b) }'; }
# real PATH MEGABYTES: файл с настоящими данными
real() { mkdir -p "$(dirname "$1")"; dd if=/dev/zero of="$1" bs=1M count="$2" 2>/dev/null; }
# walkers: сколько обходов сейчас идёт
walkers() { count=0; for one in /proc/[0-9]*/cmdline; do if tr '\0' ' ' < "$one" 2>/dev/null | grep -q '^du -axk'; then count=$((count + 1)); fi; done; echo $count; }

# Умеет ли du пропускать папки: GNU умеет, BusyBox нет
excludes=$(du --exclude=x -s /dev/null 2>/dev/null)
mkfifo /tmp/input
sleep 600 > /tmp/input &
keeper=$!
exec 9< /tmp/input
if command -v useradd >/dev/null 2>&1; then useradd -m plain; else adduser -D plain; fi

echo "1. file systems"
mkdir -p "/mnt/my disk" /mnt/again
mount -t tmpfs -o size=8m none "/mnt/my disk"
real "/mnt/my disk/file" 2
mount --bind "/mnt/my disk" /mnt/again
systems
expect "nothing in stderr" "" "$(cat /tmp/err)"
expect "the root is there" 1 "$(awk -F '\t' '$1 == "mount" && $6 == "/"' /tmp/fs | wc -l | tr -d ' ')"
expect "with its space" 1 "$(grep -c "^space	$(device /)	" /tmp/fs)"
own=$(device '/mnt/my\040disk')
expect "a space in the place is kept" yes "$([ -n "$own" ] && echo yes)"
expect "a second place has the same device" "$own" "$(device /mnt/again)"
expect "which is asked once" "space	$own	8192	2048	6144" "$(grep "^space	$own	" /tmp/fs)"
expect "a file is told from a folder" file "$(awk -F '\t' '$6 == "/etc/hosts" { print $7 }' /tmp/fs)"
expect "no file systems of the kernel" "" "$(awk -F '\t' '$1 == "mount" && $3 ~ /^(proc|sysfs|devpts|mqueue|cgroup2)$/' /tmp/fs)"
expect "inodes are counted" yes "$(awk -F '\t' -v own="$own" '$1 == "inodes" && $2 == own { print ($3 > 0 && $4 > 0 ? "yes" : "no") }' /tmp/fs)"
su plain -s /bin/sh -c "{ echo patience=1; cat /scripts/file_systems.sh; } | sh -s" > /tmp/fs-plain 2>&1
expect "a user sees the same" "$(grep -c '^mount' /tmp/fs)" "$(grep -c '^mount' /tmp/fs-plain)"

echo "2. a layer, an image and a silent file system"
# Настоящие слой и сеть здесь не подключить: подменяются ответ ядра и df.
cat > /tmp/mountinfo <<'EOF'
1 0 8:1 / / rw - ext4 /dev/sda1 rw
2 1 8:1 /var/lib/docker /var/lib/docker rw - ext4 /dev/sda1 rw
3 1 0:50 / /var/lib/docker/overlay2/abc/merged rw - overlay overlay rw
4 1 7:0 / /snap/core/1 ro shared:1 master:2 - squashfs /dev/loop0 ro
5 1 0:60 / /mnt/dead rw - nfs4 files:/srv\040a rw
6 1 0:61 / /mnt/dead2 rw - fuse.sshfs me@there:/ rw
7 1 0:62 / /mnt/dead3 rw - cifs //nas/share rw
8 1 8:2 / /old rw - ext4 /dev/sdb1 rw
9 1 8:3 / /old rw - xfs /dev/sdc1 rw
EOF
mkdir /tmp/fake
cat > /tmp/fake/df <<'EOF'
#!/bin/sh
case $2 in
  /mnt/dead*) exec sleep 30 ;;
  *) echo "Filesystem 1024-blocks Used Available Capacity Mounted on"; [ "$1" = -Pi ] && { echo "/dev/a b 12 1000 40 960 4% $2"; exit; }; echo "/dev/a b 12 1000 250 700 27% $2" ;;
esac
EOF
chmod +x /tmp/fake/df
from=$(date +%s)
{ echo patience=1; echo 'PATH=/tmp/fake:$PATH'; sed 's|/proc/self/mountinfo|/tmp/mountinfo|' /scripts/file_systems.sh; } | sh -s > /tmp/fs 2>&1
spent=$(($(date +%s) - from))
expect "a healthy disk is read beside it" "space	8:1	1000	250	700" "$(grep "^space	8:1" /tmp/fs)"
expect "its inodes too" "inodes	8:1	1000	40" "$(grep "^inodes	8:1" /tmp/fs)"
expect "all three are silent" "silent	0:60 silent	0:61 silent	0:62" "$(grep ^silent /tmp/fs | tr '\n' ' ' | sed 's/ $//')"
expect "they are waited for twice at most" yes "$([ $spent -le 4 ] && echo yes || echo "no: $spent s")"
expect "a layer is not a disk" "" "$(grep overlay /tmp/fs)"
expect "an image is told by its type" squashfs "$(awk -F '\t' '$1 == "mount" && $6 == "/snap/core/1" { print $3 }' /tmp/fs)"
expect "a disk under another one is not shown" "xfs" "$(awk -F '\t' '$1 == "mount" && $6 == "/old" { print $3 }' /tmp/fs)"
expect "a space in the source is kept" 'files:/srv\040a' "$(awk -F '\t' '$6 == "/mnt/dead" { print $4 }' /tmp/fs)"

echo "3. the walk"
folder=/t
real /t/deep/a/b/c/d/e/f/deep.bin 6
real /t/links/one 4; ln /t/links/one /t/links/two
dd if=/dev/zero of=/t/sparse.img bs=1 count=1 seek=524287999 2>/dev/null
real "/t/two  spaces.bin" 3
real "$(printf '/t/broken/x\n999999999\t/t/forged')" 5
real "$(printf '/t/ends/tail\n')x" 1; mv "$(printf '/t/ends/tail\n')x" "$(printf '/t/ends/tail\nq')"
real /t/other/inside 1; mount -t tmpfs none /t/other; real /t/other/foreign 7
mkdir "/t/again [1]*"; mount --bind /t/deep "/t/again [1]*"
real /t/closed/hidden 9; chmod 700 /t/closed
i=0; while [ $i -lt 40 ]; do echo "$i" > /t/small$i; i=$((i + 1)); done
measure root $folder
expect "nothing in stderr" "" "$(cat /tmp/err)"
expect "the walk is whole" "0 yes 0" "$(section walk | awk '{ print $1, ($2 > 60 ? "yes" : "no"), $3 }')"
expect "a deep file is found" yes "$(near 6144 "$(deep "" /a/b/c/d/e/f/deep.bin)")"
expect "and the folders on the way" yes "$(near 6144 "$(deep "" /a/b)")"
expect "two names are counted once" yes "$(near 4096 "$(size /links)")"
expect "a sparse file is not large" "" "$(size /sparse.img)"
expect "spaces in a name are kept" yes "$(near 3072 "$(size "/two  spaces.bin")")"
expect "a forged path is not there" "" "$(section entries | awk -F '\t' '$1 == 999999999 || $3 ~ /forged/')"
expect "its file is told without a name" "broken $folder$unusual/broken/x" "$(section entries | awk -F '\t' '$2 == "broken" && $1 > 5000 { print $2, $3 }' | sort -u)"
expect "another disk is not walked" "" "$(size /other/foreign)"
# Папка deep посчитана один раз, где бы её ни показал du.
expect "the whole is the sum of its parts" yes "$(near 28890 "$(size "")")"
expect "small ones are not listed" "" "$(section entries | grep small)"
expect "the largest is the first" "$folder$unusual" "$(section entries | head -1 | cut -f 3)"
expect "a folder is told from a file" "directory regular file" "$(section facts | awk -F '|' -v at="$folder$unusual" '$4 == at "/links" || $4 == at "/two  spaces.bin" { print $3 }' | sort | tr '\n' ' ' | sed 's/ $//')"
expect "a file has its length" 3145728 "$(section facts | awk -F '|' -v at="$folder$unusual" '$4 == at "/two  spaces.bin" { print $2 }')"
expect "the used space of the disk" yes "$(section used | awk '{ print ($1 > 0 ? "yes" : "no") }')"
expect "it is not a place of a disk" "" "$(section place)"
if [ -n "$excludes" ]; then
  expect "a folder mounted again is left out" "" "$(section entries | grep again)"
fi

echo "4. folders mounted more than once"
folder=/m
real /m/own/big 20; real /m/other/x 3; real /away/y 6; mkdir -p /m/in /m/in2 /m/copy
mount --bind /m/own /m/own; mount --bind /away /m/in; mount --bind /away /m/in2; mount --bind /m/own /m/copy
measure root $folder
expect "one mounted on itself is counted, and every other once" yes "$(near 29700 "$(size "")")"
if [ -n "$excludes" ]; then
  expect "in its own place" "20480 6144" "$(size /own/big) $(size /in/y)"
  expect "and not in the others" " " "$(size /copy/big) $(size /in2/y)"
fi
mkdir /few; echo x > /few/a; folder=/few
measure root $folder
expect "a small folder is told by its size" "yes 1" "$(near 8 "$(size "")") $(section entries | wc -l | tr -d ' ')"

echo "5. another user, other folders"
folder=/t
measure plain $folder
expect "a closed folder is counted" "1 1" "$(section walk | awk '{ print $1, $3 }')"
expect "and not shown" "" "$(size /closed)"
measure root /nowhere
expect "no such folder" "MM nofolder MM end" "$(grep . /tmp/out | tr '\n' ' ' | sed 's/ $//')"
folder=/t/other
measure root $folder
expect "a place of a disk is known" "/	tmpfs" "$(section place)"
expect "its size" yes "$(near 7168 "$(size "")")"
folder=/
measure root /
expect "the whole disk" 1 "$(section entries | awk -F '\t' -v path="$unusual" '$3 == path' | wc -l | tr -d ' ')"
expect "a file in it" yes "$(near 6144 "$(deep /t /a/b/c/d/e/f/deep.bin)")"
mkdir -p "/t/we ird%s\\x"; mount -t tmpfs none "/t/we ird%s\\x"; real "/t/we ird%s\\x/in" 2
folder='/t/we ird%s\x'
measure root "$folder"
expect "an odd name of the folder" "/	tmpfs yes" "$(section place) $(near 2048 "$(size /in)")"

echo "6. the end of the walk"
# Обход, который не кончается сам: программа du печатает и ждёт.
cat > /tmp/fake/du <<'EOF'
#!/bin/sh
for last; do :; done
case $1 in --exclude=x) exit 1 ;; esac
printf '2048\t%s/whole\n4096\t%s/next\n8192\t%s/cu' "$last" "$last" "$last"
exec sleep 30
EOF
chmod +x /tmp/fake/du
folder=/t
PATH="/tmp/fake:$PATH" measure root $folder 1024 1
expect "the time ran out" yes "$(section walk | awk '{ print ($1 > 1 ? "yes" : "no") }')"
expect "what was measured is told" "2048 4096" "$(size /whole) $(size /next)"
expect "the cut line is not" "" "$(section entries | grep 'cu$')"
for how in word end; do
  mkfifo /tmp/one
  if [ $how = word ]; then { sleep 1; echo stop; sleep 5; } > /tmp/one & else sleep 1 > /tmp/one & fi
  from=$(date +%s)
  exec 8<&9 9< /tmp/one
  PATH="/tmp/fake:$PATH" measure root $folder
  exec 9<&8 8<&-
  expect "stopped by the $how of the input" yes "$([ $(($(date +%s) - from)) -le 4 ] && echo yes)"
  rm /tmp/one
done
mkdir /big; i=0; while [ $i -lt 200 ]; do mkdir /big/$i; (cd /big/$i && i=0 && while [ $i -lt 100 ]; do : > f$i; i=$((i + 1)); done); i=$((i + 1)); done
measure root /big 0
expect "no more than the limit is listed" 5000 "$(section entries | wc -l | tr -d ' ')"
expect "all of them are counted" 20201 "$(section walk | cut -d ' ' -f 2)"
expect "no walk is left" 0 "$(walkers)"
expect "nor a walk that would not end itself" "" "$(cat /proc/[0-9]*/cmdline 2>/dev/null | tr '\0' ' ' | grep -o 'sleep 3[0]')"

echo "7. deleted files"
folder=/t
sh -c 'exec 7>/t/gone.log; dd if=/dev/zero bs=1M count=3 >&7 2>/dev/null; rm /t/gone.log; sleep 60 & exec sleep 60' &
holder=$!
mkdir -p /mem; mount -t tmpfs none /mem
sh -c 'exec 7>/mem/gone; dd if=/dev/zero bs=1M count=2 >&7 2>/dev/null; rm /mem/gone; exec sleep 60' &
sleep 1
measure root $folder
expect "a held file is told" "6144 /t/gone.log 2" "$(section held | awk -F '\t' -v pid=$holder '$5 == pid { print $3, $7, $4 }')"
expect "with every process that holds it" 2 "$(section held | grep -c '/t/gone.log')"
expect "it is one file" 1 "$(section held | grep '/t/gone.log' | cut -f 1,2 | sort -u | wc -l | tr -d ' ')"
expect "the name of the process" sleep "$(section names | awk -F '\t' -v pid=$holder '$1 == pid { print $2 }')"
number=$(section held | awk -F '\t' '$7 == "/mem/gone" { print $1 }')
expect "a file in memory is told by its device" tmpfs "$(section devices | awk -F '\t' -v number="$number" '{ split($2, d, ":") } d[1] * 256 + d[2] % 256 + int(d[2] / 256) * 1048576 == number { print $3; exit }')"
mount=$(section held | awk -F '\t' -v pid=$holder '$5 == pid { print $6 }')
expect "and by the number of its mount" / "$(section devices | awk -F '\t' -v mount="$mount" '$1 == mount { print $5 }')"
# Один файл у множества процессов не вытесняет другие.
real /h/one 9; real /h/two 5
sleep 60 7< /h/two &
exec 7< /h/one
i=0; while [ $i -lt 230 ]; do sleep 60 & i=$((i + 1)); done
exec 7<&-
unlink /h/one; unlink /h/two
measure root $folder
expect "a file of many processes does not push out the others" "20 230 1 1" "$(section held | awk -F '\t' '$7 == "/h/one" { one++; all = $4 } $7 == "/h/two" { two++; its = $4 } END { print one, all, two, its }')"
measure plain $folder
expect "a user sees no processes of others" "" "$(section held)"
expect "the answer has its end" "MM end" "$(tail -1 /tmp/out)"

kill $keeper
exit $failed
