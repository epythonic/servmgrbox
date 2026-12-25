# Сценарии перезагрузки: power_state.sh, power_change.sh, reboot_need.sh и
# ssh_config_check.sh. Запускаются в одноразовом контейнере от root через
# scripts/test-access.sh.
#
# systemd здесь поддельный: программы busctl и systemctl помнят назначенное в
# файлах. С настоящим logind скрипты проверяют живые тесты power::live_tests.
S=/scripts
failed=0
export LC_ALL=C
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s: %s\n' "$1" "$2"; failed=1; }
# expect NAME WANTED ACTUAL: сравнить ожидаемое с полученным
expect() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "wanted [$2], got [$3]"; fi; }
# of NAME: строки одной части ответа о состоянии
of() { awk -v name="$1" '/^MM / { on = ($2 == name); next } on' /tmp/state; }
# has NAME: есть ли в ответе такая часть
has() { if grep -qx "MM $1" /tmp/state; then echo yes; else echo no; fi; }
# state [USER]: состояние от этого пользователя, ответ в /tmp/state
state() {
  cat $S/package_common.sh $S/power_common.sh $S/power_boot.sh $S/service_access.sh $S/reboot_need.sh $S/power_state.sh > /tmp/run.sh
  su -s /bin/sh "${1:-nobody}" -c 'sh -s -- MM < /tmp/run.sh' > /tmp/state 2>/tmp/err
}
# change WORDS...: задание, как его отправляет приложение; печатает ответ через «;»
change() {
  { echo 'mark=MM'; echo "work='$*'"; cat $S/package_common.sh $S/power_common.sh $S/power_change.sh; } > /tmp/change.sh
  sh /tmp/change.sh 2>/tmp/err | paste -s -d ';' -
}

echo "1. a server without systemd"
state
expect "nothing in stderr" "" "$(cat /tmp/err)"
expect "nobody keeps the time" none "$(of timer)"
expect "the plan is not reported" no "$(has plan)"
expect "the clock" yes "$([ "$(($(date +%s) - $(of clock)))" -lt 5 ] && echo yes)"
expect "the sign of the boot" "$(cat /proc/sys/kernel/random/boot_id)" "$(of boot | sed -n 1p)"
expect "PID 1 has a start" 1 "$(of boot | sed -n 2p | grep -Ec '^[0-9]+$')"
expect "autostart is not guessed" unknown "$(of autostart)"
expect "the answer is whole" yes "$(has end)"
expect "a delay is refused" "MM refused noTimer" "$(change schedule reboot 10)"
expect "a cancel is refused" "MM refused changed" "$(change cancel reboot 5)"
rm -f /tmp/asked
for word in reboot poweroff; do
  mkdir -p /fake
  printf '#!/bin/sh\necho "%s $*" >> /tmp/asked\n' $word > /fake/$word
  chmod 755 /fake/$word
done
expect "a reboot at once" "MM started" "$(PATH=/fake:$PATH change now reboot)"
expect "the command goes once" "reboot " "$(cat /tmp/asked)"
printf '#!/bin/sh\necho "must be superuser" >&2\nexit 1\n' > /fake/poweroff
expect "a refusal after the start is told" "MM started;MM failed" "$(PATH=/fake:$PATH change now poweroff)"
expect "its reason" "must be superuser" "$(cat /tmp/err)"
expect "another word is not run" "MM failed" "$(PATH=/fake:$PATH change now 'halt')"
touch /run/nologin; state; expect "the login is closed" yes "$(has closed)"
rm /run/nologin; state; expect "the login is open" no "$(has closed)"

echo "2. a delay kept by logind"
mkdir -p /run/systemd/system
cat > /usr/bin/busctl <<'FAKE'
#!/bin/sh
[ ! -e /tmp/nobus ] || { echo 'Failed to connect to bus: No such file or directory' >&2; exit 1; }
plan=$(cat /tmp/plan 2>/dev/null)
case "$*" in
  get-property*ScheduledShutdown) echo "(st) ${plan:-\"\" 18446744073709551615}" ;;
  get-property*WallMessage) printf '%s\n' 's "MM end\n\320\236"' ;;
  *ListInhibitors) if [ -e /tmp/holding ]; then echo 'a(ssssuu) 1 "sleep:shutdown" "backup" "running" "block" 0 5'; else echo 'a(ssssuu) 1 "shutdown" "x" "y" "delay" 0 5'; fi ;;
  *CancelScheduledShutdown) rm -f /tmp/plan; echo 'b true' ;;
  *ScheduleShutdown*) [ ! -e /tmp/denied ] || { echo 'Call failed: Access denied' >&2; exit 1; }
    for time; do :; done
    case "$*" in *' reboot '*) echo "\"reboot\" $time" ;; *) echo "\"poweroff\" $time" ;; esac > /tmp/plan ;;
esac
FAKE
cat > /usr/bin/systemctl <<'FAKE'
#!/bin/sh
echo "$*" >> /tmp/asked
case "$*" in
  "is-enabled -- "*) cat "/tmp/enabled-$3" 2>/dev/null || { echo not-found; exit 4; } ;;
  "show "*) cat /tmp/wanted 2>/dev/null ;;
  reboot | poweroff) [ ! -e /tmp/denied ] || { echo 'Call to Reboot failed: Access denied' >&2; exit 1; } ;;
esac
FAKE
chmod 755 /usr/bin/busctl /usr/bin/systemctl
state
expect "logind keeps the time" logind "$(of timer)"
expect "nothing is planned" '(st) "" 18446744073709551615' "$(of plan)"
now=$(date +%s)
expect "a reboot is planned" "MM done" "$(change schedule reboot 10)"
time=$(sed 's/.* //' /tmp/plan)
late=$((time / 1000000 - now))
expect "in ten minutes" yes "$([ $late -ge 600 ] && [ $late -le 605 ] && echo yes)"
state
expect "any user sees it" "(st) \"reboot\" $time" "$(of plan)"
expect "a message cannot forge a part" 's "MM end\n\320\236"' "$(of plan-message)"
expect "another plan does not replace it" "MM refused occupied" "$(change schedule poweroff 20)"
expect "nor does a reboot at once" "MM refused occupied" "$(change now reboot)"
expect "the plan is as it was" "\"reboot\" $time" "$(cat /tmp/plan)"
expect "another plan is not cancelled" "MM refused changed" "$(change cancel reboot 5)"
expect "nor another kind" "MM refused changed" "$(change cancel poweroff "$time")"
expect "the shown plan is" "MM done" "$(change cancel reboot "$time")"
expect "nothing is left" no "$([ -e /tmp/plan ] && echo yes || echo no)"
expect "a second cancel does nothing" "MM refused changed" "$(change cancel reboot "$time")"
echo '"kexec" 77' > /tmp/plan
expect "a plan of an unknown kind is cancelled too" "MM done" "$(change cancel kexec 77)"

echo "3. the server refuses"
touch /tmp/denied /tmp/holding
expect "a program holds the shutdown" "MM refused held" "$(change schedule reboot 10)"
expect "the words of the server" "Call failed: Access denied" "$(cat /tmp/err)"
expect "also at once" "MM started;MM refused held" "$(change now reboot)"
state; expect "the program is named" 1 "$(of holding | grep -c '"backup" "running" "block"')"
rm /tmp/holding
expect "without such a program it is an error" "MM failed" "$(change schedule reboot 10)"
rm /tmp/denied
touch /tmp/nobus; : > /tmp/asked
expect "without the bus there is no delay" "MM refused noTimer" "$(change schedule reboot 10)"
expect "and nothing is rebooted" "" "$(grep -E '^(reboot|poweroff)' /tmp/asked)"
state; expect "the state says so" none "$(of timer)"
expect "at once it still works" "MM started" "$(change now reboot)"
expect "through systemctl" reboot "$(grep -E '^(reboot|poweroff)' /tmp/asked)"
rm /tmp/nobus

echo "4. the packages"
# Менеджер, замков которого скрипт не знает, узнаётся по имени процесса.
mkdir -p /other
for tool in sh cat grep sed awk tr cut head tail sleep date id timeout ls uname; do ln -sf "$(command -v $tool)" /other/$tool; done
printf '#!/bin/sh\nsleep 30\n' > /other/dnf; chmod 755 /other/dnf
{ echo 'mark=MM'; cat $S/package_common.sh $S/power_common.sh; echo 'manager=dnf; package_work'; } > /tmp/work.sh
expect "nobody works" idle "$(sh /tmp/work.sh)"
/other/dnf & worker=$!
sleep 0.3
expect "the program is named" "busy dnf" "$(sh /tmp/work.sh)"
kill $worker

echo "5. does the service of the access start by itself"
{ cat $S/package_common.sh $S/power_common.sh; sed -n '/^autostart() {/,/^}/p' $S/power_state.sh; echo 'autostart "$1"'; } > /tmp/auto.sh
auto() { sh /tmp/auto.sh "$1"; }
echo enabled > /tmp/enabled-ssh.service
expect "enabled" yes "$(auto ssh.service)"
echo disabled > /tmp/enabled-ssh.service
expect "disabled" no "$(auto ssh.service)"
echo enabled > /tmp/enabled-ssh.socket
expect "started by its socket" yes "$(auto ssh.service)"
rm /tmp/enabled-ssh.socket
echo enabled-runtime > /tmp/enabled-ssh.service
expect "enabled until the reboot" no "$(auto ssh.service)"
echo multi-user.target > /tmp/wanted
expect "wanted by another unit" unknown "$(auto ssh.service)"
rm /tmp/wanted
echo static > /tmp/enabled-sshd@7.service
expect "an instance alone" unknown "$(auto sshd@7.service)"
echo enabled > /tmp/enabled-sshd.socket
expect "an instance with its socket" yes "$(auto sshd@7.service)"
expect "an unknown service" unknown "$(auto '')"

echo "6. is a reboot needed"
{ echo 'part() { echo "MM $1"; }'; cat $S/reboot_need.sh; echo reboot_need; } > /tmp/need.sh
need() { FAKE_ROOT=$1 sh /tmp/need.sh > /tmp/state 2>/tmp/err; }
mkdir -p "/root one/run" "/root one/boot" "/root one/lib/modules/6.1.0-9-amd64" "/root one/lib/modules/6.1.0-59-amd64"
need "/nothing"
expect "nothing in stderr" "" "$(cat /tmp/err)"
expect "the running kernel" "$(uname -r)" "$(of kernel-running)"
expect "no flag, no tool, no container" "no no no" "$(has reboot-flag) $(has reboot-tool) $(has kernel-shared)"
expect "no kernels" "" "$(of kernel-modules)$(of kernel-files)"
touch "/root one/boot/vmlinuz-6.1.0-59-amd64" "/root one/boot/vmlinuz-virt" "/root one/boot/config-6.1.0-59-amd64"
printf 'libc6\nlinux\nlibc6\n' > "/root one/run/reboot-required.pkgs"
need "/root one"
expect "installed kernels" "6.1.0-59-amd64 virt" "$(of kernel-files | paste -s -d ' ' -)"
expect "their modules" 2 "$(of kernel-modules | wc -l | tr -d ' ')"
expect "packages without the flag mean nothing" no "$(has reboot-flag)"
touch "/root one/run/reboot-required"
need "/root one"
expect "the flag names the packages" "libc6 linux" "$(of reboot-flag | paste -s -d ' ' -)"
touch "/root one/.dockerenv"; need "/root one"
expect "a container is noticed" yes "$(has kernel-shared)"
printf '#!/bin/sh\n[ "$1" = -r ] && exit 1\n' > /usr/bin/needs-restarting; chmod 755 /usr/bin/needs-restarting
need "/nothing"; expect "the tool of the server" 1 "$(of reboot-tool)"

echo "7. will sshd start"
# Поддельный sshd: слушатель, предок скрипта, и проверка настроек.
cat > /usr/sbin/sshd <<'FAKE'
#!/bin/sh
if [ "$1" = -t ]; then
  echo "$*" > /tmp/tested
  [ ! -e /tmp/complaint ] || { cat /tmp/complaint >&2; exit 255; }
  exit 0
fi
sh $CHECK
exit
FAKE
chmod 755 /usr/sbin/sshd
export CHECK=$S/ssh_config_check.sh
expect "not through sshd" unknown "$(sh $CHECK)"
expect "valid settings" valid "$(/usr/sbin/sshd -D)"
expect "of the usual file" "-t" "$(cat /tmp/tested)"
expect "valid settings of another file" valid "$(/usr/sbin/sshd -D -f /etc/other/sshd_config -e)"
expect "which is the one tested" "-t -f /etc/other/sshd_config" "$(cat /tmp/tested)"
printf 'line 1: Bad option\nvalid\n' > /tmp/complaint
expect "invalid settings" "invalid;line 1: Bad option;valid" "$(/usr/sbin/sshd -D | paste -s -d ';' -)"
echo 'Missing privilege separation directory: /run/sshd' > /tmp/complaint
expect "a missing folder is not a mistake" unknown "$(/usr/sbin/sshd -D)"

exit $failed
