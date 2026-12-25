# Сценарии скрипта включения файрвола с откатом (firewall_change.sh) на UFW.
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
# dirs: сколько каталогов отката осталось
dirs() { ls -d /run/servmgrbox-firewall-* /tmp/servmgrbox-firewall-* 2>/dev/null | wc -l | tr -d ' '; }
# reset: выключить файрвол и стереть правила
reset() { ufw --force reset >/dev/null 2>&1; rm -f /etc/ufw/*.rules.2* 2>/dev/null; }

echo "1. enabling adds the SSH rule first and stays on after it is confirmed"
reset
out=$(sh $S enable ufw 2222 yes 3); rc=$?
dir=${out#armed }
expect "exit status" 0 $rc
expect "answer names the rollback directory" yes "$(case "$out" in "armed /run/servmgrbox-firewall-"??????|"armed /tmp/servmgrbox-firewall-"??????) echo yes ;; *) echo "$out" ;; esac)"
expect "firewall is active" active "$(state)"
expect "the SSH rule was added" "ufw allow 2222/tcp;" "$(added)"
expect "the directory is private" 700 "$(stat -c %a "$dir")"
out=$(sh $S confirm "$dir"); rc=$?
expect "confirm" "0 confirmed" "$rc $out"
expect "no rollback directory is left" 0 "$(dirs)"
sleep 5
expect "still active after the deadline" active "$(state)"

echo "2. without a confirmation the firewall is turned off by the deadline"
reset
out=$(sh $S enable ufw 2222 yes 2); rc=$?
dir=${out#armed }
expect "enabled first" "0 active" "$rc $(state)"
sleep 5
expect "turned off after the deadline" inactive "$(state)"
expect "no rollback directory is left" 0 "$(dirs)"
out=$(sh $S confirm "$dir"); rc=$?
expect "a late confirmation is told so" "10 expired" "$rc $out"
expect "and does not turn it back on" inactive "$(state)"

echo "3. a rule that already limits SSH to some addresses is not widened"
reset
ufw allow from 203.0.113.5 to any port 2222 proto tcp >/dev/null
out=$(sh $S enable ufw 2222 no 30); rc=$?
dir=${out#armed }
expect "exit status" 0 $rc
expect "rules are unchanged" "ufw allow from 203.0.113.5 to any port 2222 proto tcp;" "$(added)"
sh $S confirm "$dir" >/dev/null

echo "4. a firewall that is already on is left alone"
out=$(sh $S enable ufw 2222 yes 2); rc=$?
expect "answer" "0 already" "$rc $out"
expect "no rollback is armed" 0 "$(dirs)"
sleep 4
expect "still active" active "$(state)"
expect "no rule was added" "ufw allow from 203.0.113.5 to any port 2222 proto tcp;" "$(added)"

echo "5. an immediate rollback turns the firewall off and disarms the timer"
reset
out=$(sh $S enable ufw 22 yes 30); dir=${out#armed }
out=$(sh $S rollback "$dir"); rc=$?
expect "answer" "0 rolled-back" "$rc $out"
expect "firewall is off" inactive "$(state)"
expect "no rollback directory is left" 0 "$(dirs)"
out=$(sh $S rollback "$dir"); rc=$?
expect "a repeated rollback is harmless and says there is nothing left" "11 gone" "$rc $out"

echo "6. a firewall that cannot be enabled is left off with the reason"
reset
mkdir -p /stub && cat >/stub/ufw <<'STUB'
#!/bin/sh
# Подставной ufw: отказывает во включении, остальное передаёт настоящему.
case "$*" in *"--force enable"*) echo "ERROR: problem running ufw-init" >&2; exit 1 ;; esac
exec /usr/sbin/ufw "$@"
STUB
chmod +x /stub/ufw
out=$(PATH=/stub:$PATH sh $S enable ufw 22 yes 30 2>/tmp/err); rc=$?
expect "exit status" 16 $rc
expect "nothing on stdout" "" "$out"
expect "the reason is reported" yes "$(grep -q 'could not be enabled' /tmp/err && grep -q 'ufw-init' /tmp/err && echo yes || cat /tmp/err)"
expect "firewall is off" inactive "$(state)"
expect "no rollback directory is left" 0 "$(dirs)"

echo "7. wrong arguments change nothing"
reset
for arguments in "enable ufw 22x yes 30" "enable nft 22 yes 30" "enable ufw 22 maybe 30" "enable ufw 22 yes soon" "status"; do
  # shellcheck disable=SC2086
  sh $S $arguments >/dev/null 2>&1; rc=$?
  expect "[$arguments]" "12 inactive 0" "$rc $(state) $(dirs)"
done
mkdir /tmp/servmgrbox-other && : >/tmp/servmgrbox-other/armed
out=$(sh $S confirm /tmp/servmgrbox-other); rc=$?
expect "a foreign directory is not accepted" "10 expired yes" "$rc $out $([ -f /tmp/servmgrbox-other/armed ] && echo yes)"
ln -s /etc /tmp/servmgrbox-firewall-linked
out=$(sh $S confirm /tmp/servmgrbox-firewall-linked); rc=$?
expect "a link in place of the directory is not followed" "10 expired yes" "$rc $out $([ -f /etc/passwd ] && echo yes)"
rm -f /tmp/servmgrbox-firewall-linked

echo "8. the confirmation and the deadline cannot both win"
reset
out=$(sh $S enable ufw 22 yes 2); dir=${out#armed }
sleep 1.9
out=$(sh $S confirm "$dir"); rc=$?
sleep 3
case "$rc $out $(state)" in
  "0 confirmed active"|"10 expired inactive") ok "the answer matches the state ($out, $(state))" ;;
  *) bad "the answer matches the state" "$rc $out $(state)" ;;
esac

echo "10. a firewall that cannot be turned off at once is turned off later"
reset
cat >/stub/ufw <<'STUB'
#!/bin/sh
# Подставной ufw: пока есть /stub/broken, выключение отказывает.
[ "$1" = disable ] && [ -e /stub/broken ] && { echo "ERROR: problem running iptables" >&2; exit 1; }
exec /usr/sbin/ufw "$@"
STUB
chmod +x /stub/ufw
out=$(PATH=/stub:$PATH sh $S enable ufw 22 yes 2); dir=${out#armed }
: >/stub/broken
out=$(PATH=/stub:$PATH sh $S rollback "$dir" 2>/tmp/err); rc=$?
expect "the failure is not called a rollback" "17 active" "$rc$out $(state)"
expect "the reason is reported" yes "$(grep -q 'problem running iptables' /tmp/err && echo yes || cat /tmp/err)"
sleep 4
rm -f /stub/broken
sleep 5
expect "the server turned it off by itself" inactive "$(state)"
expect "no rollback directory is left" 0 "$(dirs)"

echo "9. a firewall that comes up after the deadline is not left on without a rollback"
reset
cat >/stub/ufw <<'STUB'
#!/bin/sh
# Подставной ufw: включение идёт дольше срока отката, остальное без задержки.
case "$*" in *"--force enable"*) sleep 3 ;; esac
exec /usr/sbin/ufw "$@"
STUB
chmod +x /stub/ufw
out=$(PATH=/stub:$PATH sh $S enable ufw 22 yes 1 2>/tmp/err); rc=$?
expect "exit status" 16 $rc
expect "nothing on stdout" "" "$out"
expect "the reason is reported" yes "$(grep -q 'longer than the rollback deadline' /tmp/err && echo yes || cat /tmp/err)"
sleep 2
expect "firewall is off" inactive "$(state)"
expect "no rollback directory is left" 0 "$(dirs)"

exit $failed
