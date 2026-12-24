# Сценарии скриптов раздела «SSH-ключи»: key_access.sh (часы, права на пути к
# файлу ключей, группы), key_write_probe.sh и sshd_settings.sh.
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

fresh; chgrp 54321 $H/.ssh; chmod 770 $H/.ssh; ask >/dev/null
expect "a group that does not exist is not private" "54321 shared" "$(of groups)"
echo 'nobody-here:x:54322:' >>/etc/group
fresh; chgrp 54322 $H/.ssh; chmod 770 $H/.ssh; ask >/dev/null
expect "nor is a group without members" "54322 shared" "$(of groups)"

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

echo "6. why a write failed"
cp /scripts/key_write_probe.sh /tmp/probe; chmod 644 /tmp/probe
# probe FILE SIZE: ответ скрипта, запущенного от пользователя keys
probe() { su keys -s /bin/sh -c "sh /tmp/probe '$1' $2" 2>&1; }
fresh
expect "nothing is wrong" open "$(probe $H/.ssh/authorized_keys 100)"
rm -r $H/.ssh
expect "the folder is not there yet" open "$(probe $H/.ssh/authorized_keys 100)"
fresh; chown -R root $H; chmod 644 $H/.ssh/authorized_keys; chmod 755 $H/.ssh
expect "neither the file nor its folder may be written" closed "$(probe $H/.ssh/authorized_keys 100)"
chown keys $H/.ssh/authorized_keys
expect "the file alone may be written" open "$(probe $H/.ssh/authorized_keys 100)"
# /small — файловая система на 64 КБ (scripts/test-access.sh).
expect "there is room for a small file" open "$(probe /small/keys 100)"
expect "there is no room for a big one" full "$(probe /small/keys 100000)"
head -c 60000 /dev/zero >/small/filler
expect "no room is left" full "$(probe /small/keys 100)"
rm /small/filler
expect "a wrong size" 64 "$(sh /tmp/probe /small/keys x >/dev/null 2>&1; echo $?)"

echo "7. the settings of sshd"
mkdir -p /tmp/bin
# settings ARGUMENTS...: запускает скрипт с подставным sshd
settings() { PATH=/tmp/bin:$PATH sh /scripts/sshd_settings.sh "$@" >/tmp/out 2>/tmp/err; echo $?; }
expect "there is no sshd" 0 "$(settings M1 keys)"
expect "and it is said" "sshd was not found" "$(of failed)"
printf '#!/bin/sh\necho "asked $*"\n' >/tmp/bin/sshd; chmod 755 /tmp/bin/sshd
expect "the settings are asked" 0 "$(settings M1 keys 10.0.0.5 10.0.0.9 2222)"
expect "for this user and this connection" \
  "asked -T -C user=keys,addr=10.0.0.5,host=10.0.0.5,laddr=10.0.0.9,lport=2222" "$(of settings)"
settings M1 keys >/dev/null
expect "an unknown connection is left out" "asked -T -C user=keys" "$(of settings)"
printf '#!/bin/sh\necho "no hostkeys available" >&2\nexit 1\n' >/tmp/bin/sshd
expect "a refusal is an answer too" 0 "$(settings M1 keys)"
expect "with the words of sshd" "no hostkeys available" "$(of failed)"
expect "and without settings" "" "$(of settings)"
# password FIELD: что сказано о пароле, если в /etc/shadow у пользователя такое поле
password() {
  sed "s|^keys:[^:]*:|keys:$1:|" /etc/shadow >/tmp/shadow && cat /tmp/shadow >/etc/shadow
  settings M1 keys >/dev/null; of password
}
expect "a password" set "$(password '$6$salt$secret')"
expect "whose hash is not printed" 0 "$(grep -c secret /tmp/out)"
expect "a locked password" none "$(password '!$6$salt$secret')"
expect "no password was ever set" none "$(password '!')"
expect "a service account" none "$(password '*')"
expect "an empty password" none "$(password '')"
settings M1 nobody-at-all >/dev/null
expect "an account from elsewhere" unknown "$(of password)"

exit $failed
