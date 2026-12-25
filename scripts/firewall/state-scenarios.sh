# Сценарии скрипта состояния файрвола (firewall_state.sh) на UFW.
# Запускаются в контейнере с правом NET_ADMIN через scripts/test-firewall.sh.
S=/scripts/firewall_state.sh
failed=0
export LC_ALL=C
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s: %s\n' "$1" "$2"; failed=1; }
# expect NAME WANTED ACTUAL: сравнить ожидаемое с полученным
expect() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "wanted [$2], got [$3]"; fi; }
# reset: выключить файрвол, стереть правила и вернуть политику
reset() {
  ufw --force reset >/dev/null 2>&1
  ufw default deny incoming >/dev/null 2>&1
  rm -f /etc/ufw/*.rules.2* 2>/dev/null
}
# read_state: запустить скрипт и запомнить ответ
read_state() { out=$(sh $S MARK "$@"); rc=$?; }
# part NAME: строки одной части ответа, через «;»
part() { printf '%s\n' "$out" | awk -v name="$1" '$0 == "MARK " name { on = 1; next } /^MARK / { on = 0 } on' | tr '\n' ';'; }
# fact NAME: значение строки «NAME значение» из части ufw
fact() { printf '%s\n' "$out" | awk -v name="$1" '$1 == name { print $2; exit }'; }
# sum: отпечаток всех настроек UFW
sum() { cat /etc/ufw/*.rules /etc/ufw/ufw.conf /etc/default/ufw | cksum; }

echo "1. a firewall that is off and empty"
reset
read_state
expect "exit status" 0 $rc
expect "it is off" no "$(fact active)"
expect "the version is read" yes "$(case "$(fact version)" in [0-9]*.[0-9]*) echo yes ;; *) fact version ;; esac)"
expect "unlisted ports are denied" deny "$(fact incoming)"
expect "no rules" "(None);" "$(part ufw-rules)"
expect "there is no firewalld part" "" "$(part firewalld)"

echo "2. the rules of a firewall that is off are still reported"
ufw allow 22/tcp >/dev/null
ufw allow from 10.0.0.0/8 to any port 5432 proto tcp >/dev/null
ufw limit 2222/tcp comment 'second ssh' >/dev/null
expect "ufw status prints none of them" "Status: inactive" "$(ufw status)"
before=$(sum)
read_state
expect "it is off" no "$(fact active)"
expect "the rules are listed in their order" "ufw allow 22/tcp;ufw allow from 10.0.0.0/8 to any port 5432 proto tcp;ufw limit 2222/tcp comment 'second ssh';" "$(part ufw-rules)"
expect "nothing was changed" "$before" "$(sum)"

echo "3. the same rules when it is on"
ufw --force enable >/dev/null
read_state
expect "it is on" yes "$(fact active)"
expect "the rules are the same" "ufw allow 22/tcp;ufw allow from 10.0.0.0/8 to any port 5432 proto tcp;ufw limit 2222/tcp comment 'second ssh';" "$(part ufw-rules)"

echo "4. the policy for unlisted ports agrees with what ufw says"
for policy in allow reject deny; do
  ufw default $policy incoming >/dev/null
  read_state
  expect "policy $policy is read from the file" "$policy" "$(fact incoming)"
  expect "and ufw says the same" "$policy" "$(ufw status verbose | sed -n 's/^Default: \([a-z]*\) (incoming).*/\1/p')"
done
ufw disable >/dev/null
ufw default allow incoming >/dev/null
read_state
expect "the policy of a firewall that is off is still read" "no allow" "$(fact active) $(fact incoming)"

echo "5. a profile is reported with its ports"
reset
printf '[Test App]\ntitle=Test\ndescription=Test\nports=7001,7002/tcp|7003/udp\n' >/etc/ufw/applications.d/servmgrbox-test
ufw allow 'Test App' >/dev/null
read_state
expect "the rule names the profile" "ufw allow 'Test App';" "$(part ufw-rules)"
expect "the profile file is in the answer" yes "$(part ufw-apps | grep -q '\[Test App\];title=Test;description=Test;ports=7001,7002/tcp|7003/udp;' && echo yes || echo no)"
rm -f /etc/ufw/applications.d/servmgrbox-test

echo "6. the address of the connection does not disturb ufw"
reset
read_state 192.0.2.10
expect "exit status" 0 $rc
expect "it is off" no "$(fact active)"

echo "7. a status that fails is not a firewall that is off"
reset
ufw allow 22/tcp >/dev/null
ufw --force enable >/dev/null
mkdir -p /stub
cat >/stub/ufw <<'STUB'
#!/bin/sh
# Подставной ufw: состояние узнать не удаётся, остальное как обычно.
[ "$1" = status ] && { echo "ERROR: problem running iptables" >&2; exit 1; }
exec /usr/sbin/ufw "$@"
STUB
chmod +x /stub/ufw
out=$(PATH=/stub:$PATH sh $S MARK); rc=$?
expect "exit status" 0 $rc
expect "neither on nor off is said" "" "$(fact active)"
expect "the words of ufw are reported" yes "$(part ufw-failed | grep -q 'problem running iptables' && echo yes || part ufw-failed)"

echo "8. a change that can still be undone is reported"
read_state
expect "nothing is pending" "" "$(part rollback)"
armed=$(sh /scripts/firewall_change.sh rule ufw 30 3 prepend deny 8080/tcp); dir=${armed#armed }
read_state
expect "an armed rollback is" "pending yes;" "$(part rollback)"
sh /scripts/firewall_change.sh confirm "$dir" >/dev/null
read_state
expect "a confirmed one is not" "" "$(part rollback)"
mkdir /run/servmgrbox-firewall-dead00
: >/run/servmgrbox-firewall-dead00/armed
echo 999999 >/run/servmgrbox-firewall-dead00/timer
read_state
expect "a rollback whose process is gone waits for nobody" "" "$(part rollback)"
rm -r /run/servmgrbox-firewall-dead00
mkdir /tmp/servmgrbox-firewall-user00
: >/tmp/servmgrbox-firewall-user00/armed
chown 65534 /tmp/servmgrbox-firewall-user00
read_state
expect "a directory of another user means nothing" "" "$(part rollback)"
rm -r /tmp/servmgrbox-firewall-user00

reset
exit $failed
