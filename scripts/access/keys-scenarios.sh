# Сценарии key_access.sh: что он сообщает о часах, правах на пути к файлу
# ключей и группах.
# Запускаются в одноразовом контейнере от root через scripts/test-access.sh.
S=/scripts/key_access.sh
failed=0
export LC_ALL=C
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s: %s\n' "$1" "$2"; failed=1; }
# expect NAME WANTED ACTUAL: сравнить ожидаемое с полученным
expect() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "wanted [$2], got [$3]"; fi; }
# account NAME: пользователь с личной группой
account() { adduser -D "$1" 2>/dev/null || useradd -m -s /bin/sh "$1"; }
# ask [NAME=VALUE...]: запускает скрипт от пользователя keys
ask() { chmod 644 /tmp/script; su keys -s /bin/sh -c "$* sh /tmp/script M1" >/tmp/out 2>/tmp/err; echo $?; }
# of PART: строки одной части
of() { awk -v name="M1 $1" '/^M1 / { on = ($0 == name); next } on' /tmp/out; }
# modes: права и путь каждой строки пути
modes() { of path | awk '{ print $2, $4 }' | paste -s -d '|' -; }

cp $S /tmp/script
account keys
account other
uid=$(id -u keys); gid=$(id -g keys)
H=/home/keys
# fresh: обычные права, файл с одной строкой
fresh() {
  rm -rf $H/.ssh $H/real
  # Числовые права в GNU chmod не снимают setgid с каталога.
  chmod g-s $H
  mkdir $H/.ssh; echo key >$H/.ssh/authorized_keys
  chown -R "keys:$gid" $H; chmod 755 $H; chmod 700 $H/.ssh; chmod 600 $H/.ssh/authorized_keys
}

echo "1. the clock, the user and the connection"
fresh
expect "exit status" 0 "$(ask "SSH_CONNECTION='10.0.0.5 5000 10.0.0.9 22' TZ=Asia/Tokyo")"
expect "nothing in stderr" "" "$(cat /tmp/err)"
expect "two readings of the clock" 2 "$(of clock | grep -Ec '^[0-9]{14}$')"
expect "the time zone of the profile is ignored" "$(date +%Y%m%d%H)" "$(of clock | sed -n 1p | cut -c1-10)"
expect "the user" "$uid|keys|$H|$H" "$(of user | paste -s -d '|' -)"
expect "the connection" "10.0.0.5 5000 10.0.0.9 22" "$(of connection)"
expect "the system" "$([ -e /etc/debian_version ] && echo yes || echo no)" "$(of debian)"

echo "2. the rights on the way to the file"
expect "the usual rights" "600 $H/.ssh/authorized_keys|700 $H/.ssh|755 $H" "$(modes)"
expect "no group may write" "" "$(of groups)"
chmod 664 $H/.ssh/authorized_keys; ask >/dev/null
expect "a file the group may write" "664 $H/.ssh/authorized_keys|700 $H/.ssh|755 $H" "$(modes)"
expect "its group is private" "$gid private" "$(of groups)"
fresh; chmod 770 $H/.ssh; ask >/dev/null
expect "a folder the group may write" "600 $H/.ssh/authorized_keys|770 $H/.ssh|755 $H" "$(modes)"
fresh; chmod 2775 $H; ask >/dev/null
expect "a home with a special bit" "600 $H/.ssh/authorized_keys|700 $H/.ssh|2775 $H" "$(modes)"
expect "its group is reported once" "$gid private" "$(of groups)"
fresh; chown other $H/.ssh/authorized_keys; ask >/dev/null
expect "a file of another user" "$(id -u other)" "$(of path | awk 'NR == 1 { print $1 }')"

echo "3. who else is in the group"
fresh; chgrp 0 $H; chmod 775 $H; ask >/dev/null
expect "the group of root is shared" "0 shared" "$(of groups)"
fresh; chmod 775 $H
sed "s/^\(keys:[^:]*:$gid:\).*/\1other/" /etc/group >/tmp/group && cat /tmp/group >/etc/group; ask >/dev/null
expect "a group with one more member is shared" "$gid shared" "$(of groups)"
sed "s/^\(keys:[^:]*:$gid:\).*/\1keys/" /etc/group >/tmp/group && cat /tmp/group >/etc/group; ask >/dev/null
expect "a group that lists only the user is private" "$gid private" "$(of groups)"

echo "4. links and missing files"
fresh; mv $H/.ssh/authorized_keys $H/real; ln -s $H/real $H/.ssh/authorized_keys; ask >/dev/null
expect "a link inside the home" "600 $H/real|755 $H" "$(modes)"
mkdir -p /srv/keys; mv $H/real /srv/keys/k; ln -sf /srv/keys/k $H/.ssh/authorized_keys; ask >/dev/null
expect "a link outside the home is followed to the root" "600 /srv/keys/k|755 /srv/keys|755 /srv|755 /" "$(modes)"
fresh; rm $H/.ssh/authorized_keys; ask >/dev/null
expect "no file" "700 $H/.ssh|755 $H" "$(modes)"
rm -r $H/.ssh; ask >/dev/null
expect "no folder" "755 $H" "$(modes)"
mkdir "/home/two words"; chown keys "/home/two words"; ask "HOME='/home/two words'" >/dev/null
expect "a home with a space" "$uid 755 /home/two words" "$(of path | awk '{ print $1, $2, $4, $5 }')"

echo "5. a wrong mark"
expect "is refused" 64 "$(sh $S 'M 1' >/dev/null 2>&1; echo $?)"
expect "so is none" 64 "$(sh $S >/dev/null 2>&1; echo $?)"

exit $failed
