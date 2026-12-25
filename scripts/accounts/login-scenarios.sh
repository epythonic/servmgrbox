# Сценарии чтения, создания и изменения учётных записей (account_list.sh,
# account_logins.sh, account_create.sh, account_change.sh). Что стало со
# входом, проверяют настоящие SSH-соединения с паролем и с ключом. Запускаются в
# одноразовом контейнере с sshd от root через scripts/test-accounts.sh.
S=/scripts
failed=0
export LC_ALL=C
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s: %s\n' "$1" "$2"; failed=1; }
# expect NAME WANTED ACTUAL: сравнить ожидаемое с полученным
expect() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "wanted [$2], got [$3]"; fi; }

ssh-keygen -A >/dev/null 2>&1; mkdir -p /run/sshd
ssh-keygen -q -t ed25519 -N '' -f /k
# Новый OpenSSH на время запирает адрес после отказов; здесь отказы — часть
# проверки. Старый этого слова не знает.
if printf 'PerSourcePenalties no\n' > /tmp/try && sshd -t -f /tmp/try 2>/dev/null; then
  cat /tmp/try >> /etc/ssh/sshd_config
fi
$(command -v sshd)
sleep 1
O="-o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -o ConnectTimeout=5"
# by_key NAME, by_password NAME PASSWORD: печатает in или out
by_key() { if [ "$(ssh -n -i /k -o BatchMode=yes $O "$1@127.0.0.1" 'echo in' 2>/dev/null)" = in ]; then echo in; else echo out; fi; }
by_password() {
  if [ "$(sshpass -p "$2" ssh -n -o PubkeyAuthentication=no -o NumberOfPasswordPrompts=1 $O "$1@127.0.0.1" 'echo in' 2>/dev/null)" = in ]; then echo in; else echo out; fi
}
# give_key NAME: положить пользователю ключ
give_key() {
  mkdir -p "/home/$1/.ssh"; cp /k.pub "/home/$1/.ssh/authorized_keys"
  chown -R "$1" "/home/$1/.ssh"; chmod 700 "/home/$1/.ssh"; chmod 600 "/home/$1/.ssh/authorized_keys"
}
field() { awk -F: -v n="$1" '$1 == n { print $'"$2"' }' "$3"; }
uid() { field "$1" 3 /etc/passwd; }
gid() { field "$1" 3 /etc/group; }
# state NAME: слово о пароле и срок, как их видит приложение
state() { sh $S/account_logins.sh M | awk -v n="$1" '$3 == n { print $1, $2 }'; }
# change MODE NAME …: печатает код выхода; вывод в /tmp/out и /tmp/err
change() { sh $S/account_change.sh "$@" >/tmp/out 2>/tmp/err; echo $?; }
create() { sh $S/account_create.sh "$@" >/tmp/out 2>/tmp/err; echo $?; }
# set_password NAME PASSWORD
set_password() { printf '%s:%s\n' "$1" "$2" | sh $S/account_change.sh password "$1" "$(uid "$1")" >/tmp/out 2>/tmp/err; echo $?; }
part() { sh $S/account_list.sh M | awk -v p="$1" '$1 == "M" { on = $2 == p; next } on'; }
pam=$(sh $S/account_logins.sh M | awk '$1 == "M" { on = $2 == "pam"; next } on')
if command -v usermod >/dev/null; then tools=shadow; else tools=busybox; fi
echo "tools: $tools, pam: $pam"

echo "1. a user for a password"
expect "created" 0 "$(create ann "" /bin/sh "" password)"
expect "the UID is reported" "$(uid ann)" "$(cat /tmp/out)"
expect "the password is set" 0 "$(set_password ann First-1x)"
give_key ann
expect "the state" "set -" "$(state ann)"
expect "enters" "in in" "$(by_password ann First-1x) $(by_key ann)"
expect "a wrong password does not" out "$(by_password ann Wrong-1x)"

echo "2. a user for keys only"
expect "created" 0 "$(create kim /home/kim "" "" key)"
give_key kim
expect "the state" "none -" "$(state kim)"
expect "enters by key only" "out in" "$(by_password kim '*') $(by_key kim)"

echo "3. locking closes both ways, unlocking returns what was there"
for user in ann kim; do
  expect "lock $user" 0 "$(change lock $user "$(uid $user)")"
  expect "$user is out" "out out" "$(by_password $user First-1x) $(by_key $user)"
  expect "locking again is harmless" 0 "$(change lock $user "$(uid $user)")"
done
case $tools in shadow) wanted="locked 1" ;; *) wanted="locked -" ;; esac
expect "the state" "$wanted" "$(state ann)"
expect "a new password does not unlock" "0 closed out out" "$(set_password ann Second-1x) $(cat /tmp/out) $(by_password ann Second-1x) $(by_key ann)"
expect "the state stays" "$wanted" "$(state ann)"
for user in ann kim; do expect "unlock $user" 0 "$(change unlock $user "$(uid $user)")"; done
expect "ann enters with the new password" "in in" "$(by_password ann Second-1x) $(by_key ann)"
expect "kim enters by key only" "none - out in" "$(state kim) $(by_password kim '') $(by_key kim)"

echo "4. a user whose password was never set"
if [ $tools = shadow ]; then useradd -m old; else adduser -D old; fi
give_key old
expect "the state" "bare -" "$(state old)"
case $pam in yes) wanted=in ;; *) wanted=out ;; esac
expect "sshd decides about the key by PAM" "$wanted" "$(by_key old)"
expect "unlock" 0 "$(change unlock old "$(uid old)")"
expect "the field is not empty" "none -" "$(state old)"
expect "the key works" in "$(by_key old)"
sed -i 's/^old:[^:]*:/old::/' /etc/shadow
expect "an empty field is noticed" "empty -" "$(state old)"
expect "and closed by unlocking" "0 none -" "$(change unlock old "$(uid old)") $(state old)"
sed -i 's/^old:[^:]*:/old:!:/' /etc/shadow
expect "a password given to such a user opens the account" "0  set - in in" "$(set_password old Third-1x) $(cat /tmp/out) $(state old) $(by_password old Third-1x) $(by_key old)"
mkdir /quiet; printf '#!/bin/sh\ncat >/dev/null\n' > /quiet/chpasswd; chmod +x /quiet/chpasswd
expect "a tool that did nothing is not a success" "12 refused notApplied old" "$(PATH=/quiet:$PATH set_password old Fourth-1x) $(cat /tmp/out)"

echo "5. no hash leaves the server"
expect "the output has none" no "$(sh $S/account_logins.sh M | grep -q '\$' && echo yes || echo no)"

echo "6. a stale or protected account"
expect "another UID" 10 "$(change lock ann 4242)"
expect "no such account" 11 "$(change lock ghost 1)"
expect "root is not locked" "12 refused isRoot root" "$(change lock root 0) $(cat /tmp/out)"

echo "7. the shell"
if [ $tools = shadow ]; then
  expect "not a program" "12 refused shellMissing /no/such" "$(change shell ann "$(uid ann)" /bin/sh /no/such) $(cat /tmp/out)"
  expect "a folder" "12 refused shellMissing /etc" "$(change shell ann "$(uid ann)" /bin/sh /etc) $(cat /tmp/out)"
  expect "relative" "12 refused badShell sh" "$(change shell ann "$(uid ann)" /bin/sh sh) $(cat /tmp/out)"
  expect "a stale shell" 10 "$(change shell ann "$(uid ann)" /bin/other /bin/bash)"
  expect "nothing changed" /bin/sh "$(field ann 7 /etc/passwd)"
  expect "changed" "0 /bin/bash" "$(change shell ann "$(uid ann)" /bin/sh /bin/bash) $(field ann 7 /etc/passwd)"
  expect "an empty field is replaced" "0 /bin/sh" "$(usermod -s '' ann; change shell ann "$(uid ann)" "" /bin/sh) $(field ann 7 /etc/passwd)"
  expect "and put back" "0 " "$(change shell ann "$(uid ann)" /bin/sh "") $(field ann 7 /etc/passwd)"
  expect "which lets in" in "$(by_key ann)"
  expect "the tool is reported" shell "$(part tools)"
else
  expect "nothing to change it with" "12 refused toolMissing usermod" "$(change shell ann "$(uid ann)" /bin/sh /bin/ash) $(cat /tmp/out)"
  expect "and it is reported" "" "$(part tools)"
fi

echo "8. creation is refused before anything is done"
mkdir -p /srv/data; echo keep > /srv/data/file
# refused NAME WANTED_OUTPUT ARGUMENTS…: отказ, после которого записи нет
refused() {
  title=$1; wanted=$2; shift 2
  before=$(cat /etc/passwd /etc/group | cksum)
  expect "$title" "12 refused $wanted" "$(create "$@") $(cat /tmp/out)"
  expect "  nothing changed" "$before" "$(cat /etc/passwd /etc/group | cksum)"
}
refused "a missing group" "groupMissing nosuch" new "" "" "ann,nosuch" key
refused "a taken name" "nameTaken ann" ann "" "" "" key
if command -v groupadd >/dev/null; then groupadd web; else addgroup web; fi
refused "a taken group name" "groupNameTaken web" web "" "" "" key
refused "an existing folder" "homeExists /srv/data" new /srv/data "" "" key
refused "a missing parent" "homeParentMissing /no" new /no/new "" "" key
refused "a relative folder" "badHome new" new new "" "" key
refused "a path that climbs" "badHome /home/../new" new /home/../new "" "" key
refused "a missing shell" "shellMissing /no/such" new "" /no/such "" key
expect "the folder keeps its owner" 0 "$(stat -c %u /srv/data)"

echo "9. groups of a new user"
printf 'domain users:x:7002:\n' >> /etc/group
[ ! -e /etc/gshadow ] || printf 'domain users:!::\n' >> /etc/gshadow
expect "created" 0 "$(create gus "" "" "web,domain users" key)"
expect "is in them" "domain users,web" "$(awk -F: '$4 ~ /(^|,)gus(,|$)/ && $1 != "gus" { print $1 }' /etc/group | sort | paste -s -d , -)"
expect "a rejected password names itself" 12 "$(printf 'nobody-here:x\n' | sh $S/account_change.sh password gus "$(uid gus)" >/tmp/out 2>/tmp/err; echo $?)"

echo "10. groups"
expect "created" 0 "$(change create-group crew)"
expect "it is a regular one" yes "$([ "$(gid crew)" -ge 1000 ] && echo yes)"
expect "a taken name" "12 refused nameTaken crew" "$(change create-group crew) $(cat /tmp/out)"
expect "another GID" 10 "$(change delete-group crew 4242)"
expect "a primary group" "12 refused primaryGroup ann" "$(change delete-group ann "$(gid ann)") $(cat /tmp/out)"
expect "the group of root" "12 refused isRoot root" "$(change delete-group root 0) $(cat /tmp/out)"
expect "deleted" "0 " "$(change delete-group crew "$(gid crew)") $(gid crew)"

echo "11. the list"
expect "local names" yes "$(part local | grep -qx ann && echo yes)"
expect "shells are programs" "" "$(part shells | while read -r s; do [ -x "$s" ] || echo "$s"; done)"
sed -i 's#^gus:\(.*\):[^:]*$#gus:\1:/no/such#' /etc/passwd
expect "a missing shell is named" /no/such "$(part missing | grep no/such)"
expect "and does not let in" out "$(give_key gus; by_key gus)"
expect "who asked" "root 0" "$(part active | head -n 2 | paste -s -d ' ' -)"
mkdir /fake
cat > /fake/getent <<'FAKE'
#!/bin/sh
case $1 in passwd) cat /etc/passwd; echo "netuser:x:5000:100::/home/netuser:/bin/sh" ;; group) cat /etc/group ;; esac
FAKE
chmod +x /fake/getent
printf '#!/bin/sh\n[ -z "$LOG" ] || { echo Username; echo "ann $LOG"; }\n' > /fake/lastlog
chmod +x /fake/lastlog
# has_part NAME: есть ли в ответе такая часть
has_part() { PATH=/fake:$PATH sh $S/account_list.sh M | grep -c "^M $1\$"; }
expect "a silent log is no log" 0 "$(has_part logins)"
expect "a log that answers is passed on" 1 "$(LOG=x; export LOG; has_part logins)"
expect "a network user is listed" "netuser" "$(PATH=/fake:$PATH part passwd | grep netuser | cut -d: -f1)"
expect "but not as a local one" "" "$(PATH=/fake:$PATH part local | grep netuser)"
expect "and is not locked" "12 refused isNetwork netuser" "$(PATH=/fake:$PATH change lock netuser 5000) $(cat /tmp/out)"

exit $failed
