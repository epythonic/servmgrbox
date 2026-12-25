# Сценарии удаления учётных записей и смены групп (account_delete.sh и
# account_groups.sh). Запускаются в одноразовом контейнере от root через
# scripts/test-accounts.sh.
D=/scripts/account_delete.sh
G=/scripts/account_groups.sh
failed=0
export LC_ALL=C
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s: %s\n' "$1" "$2"; failed=1; }
# expect NAME WANTED ACTUAL: сравнить ожидаемое с полученным
expect() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "wanted [$2], got [$3]"; fi; }
# add NAME HOME [UID]: создать запись, не трогая каталог
add() {
  if command -v useradd >/dev/null 2>&1; then
    useradd -M -d "$2" ${3:+-o -u "$3"} "$1"
  else
    adduser -D -H -h "$2" "$1" 2>/dev/null
    [ -z "$3" ] || sed -i "s/^\($1:x\):[0-9]*:/\1:$3:/" /etc/passwd
  fi
}
# own NAME HOME: создать каталог с файлом, принадлежащий пользователю
own() { mkdir -p "$2"; echo data > "$2/file"; chown -R "$1" "$2"; }
# uid NAME: UID записи; пусто, если её нет
uid() { awk -F: -v n="$1" '$1 == n { print $3 }' /etc/passwd; }
# erase NAME: строка плана о каталоге
erase() { sh $D plan "$1" | tail -n 1; }
# try NAME HOME yes|no: удалить; печатает код выхода, вывод остаётся в /tmp/out и /tmp/err
try() { sh $D delete "$1" "$(uid "$1")" "$2" "$3" >/tmp/out 2>/tmp/err; echo $?; }
# there PATH: есть ли что-то по этому пути
there() { if [ -e "$1" ]; then echo there; else echo gone; fi; }
# member NAME: дополнительные группы пользователя через запятую
member() { awk -F: -v n="$1" '{ k = split($4, m, ","); for (i = 1; i <= k; i++) if (m[i] == n) print $1 }' /etc/group | sort | paste -s -d , -; }
# others NAME: то же без основной группы: usermod может вписать в неё участника
others() { awk -F: -v n="$1" -v g="$(awk -F: -v n="$1" '$1 == n { print $4 }' /etc/passwd)" '$3 != g { k = split($4, m, ","); for (i = 1; i <= k; i++) if (m[i] == n) print $1 }' /etc/group | sort | paste -s -d , -; }
# newgroup NAME: создать группу, если её нет
newgroup() { grep -q "^$1:" /etc/group || groupadd "$1" 2>/dev/null || addgroup "$1"; }

echo "1. the plan names the UID and the home folder and changes nothing"
add alice /home/alice; own alice /home/alice
expect "plan" "uid $(uid alice)|home /home/alice|system no|crontab no|erase yes" "$(sh $D plan alice | paste -s -d '|' -)"
expect "alice is still there" there "$(there /home/alice/file)"

echo "2. without consent the home folder stays"
expect "exit status" 0 "$(try alice /home/alice no)"
expect "the account is gone" "" "$(uid alice)"
expect "the folder stays" there "$(there /home/alice/file)"

echo "3. with consent the home folder is erased"
add bob "/home/bob smith"; own bob "/home/bob smith"
expect "exit status" 0 "$(try bob "/home/bob smith" yes)"
expect "the account is gone" "" "$(uid bob)"
expect "the folder is gone" gone "$(there "/home/bob smith")"

echo "4. a folder of somebody else is never erased"
mkdir -p /srv/data /opt/other; echo keep > /srv/data/file; echo keep > /srv/file
add svc /srv
expect "one level deep" "erase no shallow" "$(erase svc)"
expect "refused" 10 "$(try svc /srv yes)"
expect "the account stays after a refusal" yes "$([ -n "$(uid svc)" ] && echo yes)"
expect "/srv stays" there "$(there /srv/file)"
add svc2 /srv/data
expect "owned by root" "erase no notOwned" "$(erase svc2)"
expect "refused" 10 "$(try svc2 /srv/data yes)"
expect "deleted without the folder" 0 "$(try svc2 /srv/data no)"
expect "/srv/data stays" there "$(there /srv/data/file)"

echo "5. shared and nested home folders stay"
add twin1 /home/twin; own twin1 /home/twin; add twin2 /home/twin
expect "shared" "erase no shared twin2" "$(erase twin1)"
expect "refused" 10 "$(try twin1 /home/twin yes)"
add outer /home/outer; own outer /home/outer
add inner /home/outer/inner; own inner /home/outer/inner
expect "another home inside" "erase no shared inner" "$(erase outer)"
expect "inside another home" "erase no shared outer" "$(erase inner)"
expect "refused" 10 "$(try outer /home/outer yes)"
expect "the nested folder stays" there "$(there /home/outer/inner/file)"

echo "6. links, missing and system folders"
mkdir -p /real; echo keep > /real/file
add linked /home/linked; ln -s /real /home/linked; chown -h linked /home/linked; chown linked /real
expect "a link" "erase no link" "$(erase linked)"
ln -s /home /people
add via /people/via; own via /people/via
expect "a path through a link" "erase no pathLink" "$(erase via)"
add nohome /home/nothing
expect "a missing folder" "erase no missing" "$(erase nohome)"
add sysdir /usr/local/thing; own sysdir /usr/local/thing
expect "a system folder" "erase no system" "$(erase sysdir)"

echo "7. mount points stay"
add mounted "/home/mo unted"; own mounted "/home/mo unted"; mkdir "/home/mo unted/disk"
mount -t tmpfs none "/home/mo unted/disk"
expect "a mount inside" "erase no mounted" "$(erase mounted)"
expect "refused" 10 "$(try mounted "/home/mo unted" yes)"
umount "/home/mo unted/disk"
expect "free again" "erase yes" "$(erase mounted)"

echo "8. protected accounts"
mkdir -p /var/www; chown 33 /var/www
system=$(awk -F: '$3 > 0 && $3 < 1000 { print $1; exit }' /etc/passwd)
expect "a system account is marked" "system yes" "$(sh $D plan "$system" | grep '^system')"
expect "and refused" 12 "$(try "$system" "$(awk -F: -v n="$system" '$1 == n { print $6 }' /etc/passwd)" no)"
expect "and stays" yes "$([ -n "$(uid "$system")" ] && echo yes)"
add toor /home/toor 0
expect "UID 0 is refused" 12 "$(try toor /home/toor no)"
expect "nobody is a system account" "system yes" "$(sh $D plan nobody | grep '^system')"

echo "9. a stale plan and a missing account"
add moved /home/moved
sh $D delete moved 4242 /home/moved no 2>/dev/null; expect "another UID" 10 $?
sh $D delete moved "$(uid moved)" /home/elsewhere no 2>/dev/null; expect "another folder" 10 $?
expect "nothing was deleted" yes "$([ -n "$(uid moved)" ] && echo yes)"
sh $D plan ghost >/dev/null 2>&1; expect "no such account" 11 $?

echo "10. a user with running processes is not deleted"
add busy /home/busy; own busy /home/busy
su -s /bin/sh busy -c 'exec sleep 60' &
sleep 1
expect "refused" 12 "$(try busy /home/busy yes)"
expect "says why" "refused busy busy" "$(cat /tmp/out)"
expect "the folder stays" there "$(there /home/busy/file)"
mkdir -p /var/spool/cron/crontabs; echo '* * * * * true' > /var/spool/cron/crontabs/busy
expect "cron jobs are mentioned" "crontab yes" "$(sh $D plan busy | grep '^crontab')"

echo "11. groups are replaced only when they are what was shown"
newgroup sudo; newgroup docker; newgroup staff2
add carol /home/carol
sh $G carol "" "sudo" ; expect "first group" "0 sudo" "$? $(member carol)"
sh $G carol "sudo" "docker,sudo"; expect "adding keeps the others" "0 docker,sudo" "$? $(member carol)"
sh $G carol "sudo" "docker" 2>/dev/null; expect "a stale list is refused" "10 docker,sudo" "$? $(member carol)"
sh $G carol "sudo,docker" "docker,nosuch" >/tmp/out; expect "a missing group is refused" "12 docker,sudo" "$? $(member carol)"
expect "and named" "refused groupMissing nosuch" "$(cat /tmp/out)"
sh $G carol "docker,sudo" "staff2,docker"; expect "swapping one" "0 docker,staff2" "$? $(member carol)"
sh $G carol "docker,staff2" ""; expect "clearing" "0 " "$? $(member carol)"
sh $G ghost "" "sudo" 2>/dev/null; expect "no such account" 11 $?

echo "12. the primary group and unusual names do not get in the way"
sh $G carol "" "carol"; expect "only the primary group" "0" "$?"
sh $G carol "$(others carol)" "carol,sudo"; expect "the primary group is skipped" "0 sudo" "$? $(others carol)"
printf 'machines$:x:7001:carol\ndomain users:x:7002:carol\n' >> /etc/group
[ ! -e /etc/gshadow ] || printf 'machines$:!::carol\ndomain users:!::carol\n' >> /etc/gshadow
sh $G carol 'sudo,machines$,domain users' 'sudo,machines$,domain users,docker' 2>/tmp/err
expect "unusual groups are kept" '0 docker,domain users,machines$,sudo' "$? $(others carol)"

echo "13. a network user joins a local group"
# Поддельные getent и usermod изображают запись, которой нет в /etc/passwd.
mkdir /fake
cat > /fake/getent <<'FAKE'
#!/bin/sh
if [ "$1" = group ]; then cat /etc/group; exit; fi
{ cat /etc/passwd; echo "netuser:x:5000:100::/home/netuser:/bin/sh"; } | grep "^$2:"
FAKE
cat > /fake/usermod <<'FAKE'
#!/bin/sh
sed -i "s/^\(docker:.*\)\$/\1,$3/" /etc/group
FAKE
chmod +x /fake/getent /fake/usermod
PATH=/fake:$PATH sh $G netuser "" "docker" 2>/tmp/err; expect "added" "0 docker" "$? $(member netuser)"
PATH=/fake:$PATH sh $G ghost "" "docker" 2>/dev/null; expect "an unknown one is still refused" 11 $?

echo "14. a server without the tools"
add plain /home/plain
for tool in userdel deluser; do path=$(command -v $tool) && mv "$path" "$path.off"; done
expect "the missing program is named" "12 refused toolMissing userdel" "$(try plain /home/plain no) $(cat /tmp/out)"
expect "nothing was deleted" yes "$([ -n "$(uid plain)" ] && echo yes)"

exit $failed
