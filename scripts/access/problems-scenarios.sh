# Сценарии признаков для центра проблем: problem_signals.sh вместе с
# file_systems.sh и problem_updates.sh. Запускаются в одноразовом контейнере от
# root через scripts/test-access.sh. systemd здесь
# подставной: настоящий проверяют живые тесты problems::live_tests. Молчащая сетевая
# файловая система проверена в disk-scenarios.sh.
S=/scripts
failed=0
export LC_ALL=C
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s: %s\n' "$1" "$2"; failed=1; }
# expect NAME WANTED ACTUAL: сравнить ожидаемое с полученным
expect() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "wanted [$2], got [$3]"; fi; }
# of NAME: строки одной части ответа без пустых
of() { awk -v name="$1" '/^MM / { on = ($2 == name); next } on && $0 != ""' /tmp/out; }
# has NAME: есть ли в ответе такая часть
has() { if grep -qx "MM $1" /tmp/out; then echo yes; else echo no; fi; }
# signals: частые признаки, как их просит приложение, от обычного пользователя
signals() {
  { echo 'mark=MM'; cat $S/problem_signals.sh; printf 'patience=1\ndisks_only=\n'; cat $S/file_systems.sh; echo 'printf "%s end\n" "$mark"'; } > /tmp/run.sh
  su -s /bin/sh nobody -c "FAKE_ROOT=$1 PATH=/fake:\$PATH sh -s < /tmp/run.sh" > /tmp/out 2>/tmp/err
}
mkdir -p /fake; chmod 755 /fake

echo "1. a server without systemd"
signals ""
expect "nothing in stderr" "" "$(cat /tmp/err)"
expect "the memory is told" 1 "$(of memory | grep -c '^MemTotal:')"
expect "the load is told" 1 "$(of load | grep -Ec '^[0-9.]+ [0-9.]+ [0-9.]+ ')"
expect "the uptime is told" 1 "$(of uptime | grep -Ec '^[0-9]+\.[0-9]+ ')"
expect "the cores are told" "$(nproc)" "$(of cores)"
expect "services are not mentioned" "no no" "$(has services) $(has services-unread)"
expect "the root disk is there" 1 "$(of disks | awk -F '\t' '$1 == "mount" && $6 == "/"' | wc -l | tr -d ' ')"
expect "inodes are counted" yes "$(of disks | grep -q '^inodes' && echo yes)"
expect "the answer is whole" yes "$(has end)"

echo "2. what the server does not tell stays empty"
mkdir -p /empty
signals /empty
expect "no memory" "" "$(of memory)"
expect "no load" "" "$(of load)"
expect "no uptime" "" "$(of uptime)"
expect "the answer is whole" yes "$(has end)"

echo "3. services of systemd"
mkdir -p /sd/run/systemd/system
cat > /fake/systemctl <<'FAKE'
#!/bin/sh
echo "$*" > /tmp/asked
case $(cat /tmp/mode) in
  none) ;;
  broken) echo 'Failed to connect to bus: No such file or directory' >&2; exit 1 ;;
  *) echo 'nginx.service loaded failed failed A web server'; echo 'MM end' ;;
esac
FAKE
chmod 755 /fake/systemctl; : > /tmp/asked; chmod 666 /tmp/asked
echo failed > /tmp/mode; signals /sd
expect "a failed service is named" "nginx.service" "$(of services | awk 'NR == 1 { print $1 }')"
expect "only failed ones are asked about" yes "$(grep -q -- '--state=failed' /tmp/asked && echo yes)"
echo none > /tmp/mode; signals /sd
expect "no failed services is an answer" "yes no" "$(has services) $(has services-unread)"
expect "and it is empty" "" "$(of services)"
echo broken > /tmp/mode; signals /sd
expect "a silent systemd is not a healthy one" "no yes" "$(has services) $(has services-unread)"
expect "its words are kept" 'Failed to connect to bus: No such file or directory' "$(of services-unread)"
expect "the disks are read anyway" yes "$(of disks | grep -q '^space' && echo yes)"
rm /fake/systemctl

echo "4. fixes and the reboot"
cat $S/package_common.sh $S/package_upgrades.sh $S/reboot_need.sh $S/problem_updates.sh > /tmp/run.sh
su -s /bin/sh nobody -c 'sh -s -- MM < /tmp/run.sh' > /tmp/out 2>/tmp/err
code=$?
expect "the exit code" 0 "$code"
if command -v apk >/dev/null; then manager=apk sources=no; else manager=apt sources=yes; fi
expect "the manager" $manager "$(of manager)"
expect "sources are told by APT only" $sources "$(has sources)"
expect "the kernel" "$(uname -r)" "$(of kernel-running)"
expect "the clock" 1 "$(of now | grep -Ec '^[0-9]+$')"
expect "the answer is whole" yes "$(has end)"

exit $failed
