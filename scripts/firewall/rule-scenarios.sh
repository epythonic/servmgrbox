# Сценарии изменения правила с откатом (firewall_change.sh, режим rule) на UFW.
# Запускаются в контейнере с правом NET_ADMIN через scripts/test-firewall.sh.
S=/scripts/firewall_change.sh
failed=0
export LC_ALL=C
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s: %s\n' "$1" "$2"; failed=1; }
# expect NAME WANTED ACTUAL: сравнить ожидаемое с полученным
expect() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "wanted [$2], got [$3]"; fi; }
# state: active или inactive
state() { ufw status | head -n 1 | sed 's/^Status: //'; }
# added: правила, добавленные пользователем, одной строкой
added() { ufw show added | tail -n +2 | tr '\n' ';'; }
# loaded: сколько загруженных в ядро правил называют порт
loaded() { ufw status | grep -c "^$1 "; }
# dirs: сколько каталогов отката осталось
dirs() { ls -d /run/servmgrbox-firewall-* /tmp/servmgrbox-firewall-* 2>/dev/null | wc -l | tr -d ' '; }
# fresh: включённый файрвол с тремя правилами
fresh() {
  ufw --force reset >/dev/null 2>&1
  rm -f /etc/ufw/*.rules.2* 2>/dev/null
  ufw allow 22/tcp >/dev/null
  ufw allow from 10.0.0.0/8 to any port 5432 proto tcp >/dev/null
  ufw allow 8080/tcp >/dev/null
  ufw --force enable >/dev/null
}
RULES="ufw allow 22/tcp;ufw allow from 10.0.0.0/8 to any port 5432 proto tcp;ufw allow 8080/tcp;"

echo "1. a confirmed rule stays, and a deny is put first"
fresh
out=$(sh $S rule ufw 3 10 prepend deny from 203.0.113.9 to any port 22 proto tcp); rc=$?
dir=${out#armed }
expect "exit status" 0 $rc
expect "answer names the rollback directory" yes "$(case "$out" in "armed /run/servmgrbox-firewall-"??????|"armed /tmp/servmgrbox-firewall-"??????) echo yes ;; *) echo "$out" ;; esac)"
expect "the deny stands above the allow" "ufw deny from 203.0.113.9 to any port 22 proto tcp;$RULES" "$(added)"
expect "the directory is private" 700 "$(stat -c %a "$dir")"
out=$(sh $S confirm "$dir"); rc=$?
expect "confirm" "0 confirmed" "$rc $out"
expect "no rollback directory is left" 0 "$(dirs)"
sleep 5
expect "the rule is still there after the deadline" "ufw deny from 203.0.113.9 to any port 22 proto tcp;$RULES" "$(added)"

echo "2. without a confirmation the rules come back by the deadline, in their order"
fresh
out=$(sh $S rule ufw 2 10 delete allow from 10.0.0.0/8 to any port 5432 proto tcp); rc=$?
dir=${out#armed }
expect "the rule in the middle was deleted" "0 ufw allow 22/tcp;ufw allow 8080/tcp;" "$rc $(added)"
expect "and unloaded" 0 "$(loaded 5432/tcp)"
sleep 5
expect "the rules are back where they were" "$RULES" "$(added)"
expect "and loaded again" 1 "$(loaded 5432/tcp)"
expect "the firewall stayed on" active "$(state)"
expect "no rollback directory is left" 0 "$(dirs)"
out=$(sh $S confirm "$dir"); rc=$?
expect "a late confirmation is told so" "10 expired" "$rc $out"
expect "and changes nothing" "$RULES" "$(added)"

echo "3. a deny over the same allow takes two commands, and a rollback on request undoes both"
fresh
ufw prepend deny 8080/tcp >/dev/null
expect "ufw itself leaves the allow in place" "$RULES" "$(added)"
out=$(sh $S rule ufw 30 3 delete allow 8080/tcp 3 prepend deny 8080/tcp); rc=$?
dir=${out#armed }
expect "the allow became a deny that stands first" "0 ufw deny 8080/tcp;ufw allow 22/tcp;ufw allow from 10.0.0.0/8 to any port 5432 proto tcp;" "$rc $(added)"
out=$(sh $S rollback "$dir"); rc=$?
expect "rollback" "0 rolled-back" "$rc $out"
expect "the allow is back" "$RULES" "$(added)"
expect "for IPv4 and IPv6" "1 1" "$(ufw status | grep -c '^8080/tcp  *ALLOW') $(ufw status | grep -c '^8080/tcp (v6)  *ALLOW')"
expect "the firewall stayed on" active "$(state)"
expect "no rollback directory is left" 0 "$(dirs)"

echo "4. a rollback never turns the firewall off, whatever the directory"
out=$(sh $S rollback /run/servmgrbox-firewall-AAAAAA); rc=$?
expect "a directory that is gone" "11 gone" "$rc $out"
expect "the firewall stayed on" active "$(state)"
out=$(sh $S rollback /etc/ufw); rc=$?
expect "a directory that is not ours" "11 gone" "$rc $out"
expect "the rules are untouched" "$RULES" "$(added)"

echo "5. a rule that ufw refuses changes nothing"
fresh
out=$(sh $S rule ufw 30 3 delete allow 8080/tcp 2 allow 70000/tcp 2>/tmp/err); rc=$?
expect "exit status" 16 $rc
expect "nothing on stdout" "" "$out"
expect "the reason is reported with the words of ufw" yes "$(grep -q 'UFW refused the rule' /tmp/err && grep -q 'Bad port' /tmp/err && echo yes || cat /tmp/err)"
expect "the first command was undone as well" "$RULES" "$(added)"
expect "and its rule is loaded again, for IPv4 and IPv6" 2 "$(loaded 8080/tcp)"
expect "no rollback directory is left" 0 "$(dirs)"
sleep 1
expect "the firewall stayed on" active "$(state)"

echo "6. without the rule files nothing is changed"
fresh
mv /etc/ufw/user.rules /etc/ufw/user.rules.kept
out=$(sh $S rule ufw 30 3 delete allow 22/tcp 2>/tmp/err); rc=$?
mv /etc/ufw/user.rules.kept /etc/ufw/user.rules
expect "exit status" 13 $rc
expect "the reason is reported" yes "$(grep -q 'were not found' /tmp/err && echo yes || cat /tmp/err)"
expect "the rules are untouched" "$RULES" "$(added)"
expect "no rollback is armed" 0 "$(dirs)"

echo "7. arguments are checked before anything is done"
for arguments in "rule ufw x 2 allow 1" "rule ufw 30" "rule ufw 30 allow 1" "rule ufw 30 3 allow 1" "rule ufw 30 0" "rule ufw 30 2 allow 1 5 allow 2" "rule nft 30 2 allow 1" "rule firewalld 30 public frob port 1/tcp" "rule firewalld 30 pub/lic add port 1/tcp" "rule firewalld 30 public add zone x" "rule firewalld 30 public add port" "rule firewalld 0 public add port 1/tcp"; do
  # shellcheck disable=SC2086
  sh $S $arguments >/dev/null 2>&1; rc=$?
  expect "[$arguments]" 12 $rc
done
expect "the rules are untouched" "$RULES" "$(added)"
expect "no rollback is armed" 0 "$(dirs)"

echo "8. a rule that takes longer than the deadline is undone"
fresh
mkdir -p /stub
cat >/stub/ufw <<'STUB'
#!/bin/sh
# Подставной ufw: удаление идёт дольше срока отката, остальное без задержки.
case "$1" in delete) sleep 3 ;; esac
exec /usr/sbin/ufw "$@"
STUB
chmod +x /stub/ufw
out=$(PATH=/stub:$PATH sh $S rule ufw 1 3 delete allow 8080/tcp 2>/tmp/err); rc=$?
expect "exit status" 16 $rc
expect "the reason is reported" yes "$(grep -q 'longer than the rollback deadline' /tmp/err && echo yes || cat /tmp/err)"
expect "the rules are back by the time the script answers" "$RULES" "$(added)"
expect "and loaded, for IPv4 and IPv6" 2 "$(loaded 8080/tcp)"
expect "no rollback directory is left" 0 "$(dirs)"

echo "9. a confirmation whose answer was lost is not mistaken for a rollback"
fresh
out=$(sh $S rule ufw 30 3 prepend deny 9090/tcp); dir=${out#armed }
sh $S confirm "$dir" >/dev/null
out=$(sh $S confirm "$dir"); rc=$?
expect "asked again, it only says that the directory is gone" "10 expired" "$rc $out"
out=$(sh $S rollback "$dir"); rc=$?
expect "so does the rollback" "11 gone" "$rc $out"
expect "and the confirmed rule stays" "ufw deny 9090/tcp;$RULES" "$(added)"

echo "10. a rollback that fails is tried again by the server"
fresh
cat >/stub/ufw <<'STUB'
#!/bin/sh
# Подставной ufw: пока есть /stub/broken, загрузка правил отказывает.
[ "$1" = reload ] && [ -e /stub/broken ] && { echo "ERROR: problem running iptables" >&2; exit 1; }
exec /usr/sbin/ufw "$@"
STUB
chmod +x /stub/ufw
kernel() { iptables -S ufw-user-input 2>/dev/null | grep -c -- "--dport 9090 -j DROP"; }
out=$(PATH=/stub:$PATH sh $S rule ufw 2 3 prepend deny 9090/tcp); dir=${out#armed }
expect "the deny is loaded" 1 "$(kernel)"
: >/stub/broken
out=$(PATH=/stub:$PATH sh $S rollback "$dir" 2>/tmp/err); rc=$?
expect "the failure is not called a rollback" "17" "$rc$out"
sleep 4
expect "past the deadline the copy of the rules is still there" yes "$([ -f "$dir/user.rules" ] && echo yes)"
rm -f /stub/broken
sleep 5
expect "the server put the rules back by itself" "$RULES 0" "$(added) $(kernel)"
expect "no rollback directory is left" 0 "$(dirs)"

echo "11. several commands without a deadline are all done or none"
fresh
ufw disable >/dev/null
out=$(sh $S rule ufw 0 3 delete allow 8080/tcp 3 prepend deny 8080/tcp); rc=$?
expect "both are done" "0 done ufw deny 8080/tcp;ufw allow 22/tcp;ufw allow from 10.0.0.0/8 to any port 5432 proto tcp;" "$rc $out $(added)"
expect "nothing is left waiting" 0 "$(dirs)"
fresh
ufw disable >/dev/null
out=$(sh $S rule ufw 0 3 delete allow 22/tcp 3 frobnicate deny 22/tcp 2>/dev/null); rc=$?
expect "the second is refused and the first is undone" "16 $RULES" "$rc$out $(added)"
expect "the firewall stays off" inactive "$(state)"
expect "no rollback directory is left" 0 "$(dirs)"

echo "12. a connection the kernel knew before the change confirms nothing"
if [ -r /proc/net/nf_conntrack ]; then
  fresh
  # Соединение внутри контейнера; печатает порт клиента.
  port=$(python3 -c '
import socket
server = socket.create_server(("127.0.0.1", 5050))
client = socket.create_connection(("127.0.0.1", 5050))
print(client.getsockname()[1])')
  out=$(sh $S rule ufw 30 3 prepend deny 9090/tcp); dir=${out#armed }
  out=$(sh $S confirm "$dir" "$port" 5050); rc=$?
  expect "the known one" "14 known" "$rc $out"
  expect "the rollback still waits" 1 "$(dirs)"
  out=$(sh $S confirm "$dir" "$port" 22); rc=$?
  expect "another one" "0 confirmed" "$rc $out"
  out=$(sh $S rule ufw 30 3 delete deny 9090/tcp); dir=${out#armed }
  out=$(sh $S confirm "$dir"); rc=$?
  expect "a server that did not tell the ports can still confirm" "0 confirmed" "$rc $out"
else
  echo "  SKIPPED: this kernel does not show its connection table"
fi

ufw --force reset >/dev/null 2>&1
exit $failed
