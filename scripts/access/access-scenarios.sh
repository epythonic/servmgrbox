# Сценарии скриптов, которые выясняют права до действия: compose_probe.sh и
# signal_process.sh. Запускаются в одноразовом контейнере от root через
# scripts/test-access.sh; проверяемые скрипты идут от пользователя `u`.
C=/scripts/compose_probe.sh
S=/scripts/signal_process.sh
failed=0
export LC_ALL=C
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s: %s\n' "$1" "$2"; failed=1; }
# expect NAME WANTED ACTUAL: сравнить ожидаемое с полученным
expect() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "wanted [$2], got [$3]"; fi; }
# as_user SCRIPT ARGS...: выполнить скрипт от `u` через stdin, как приложение;
# печатает код выхода, stderr остаётся в /tmp/err
as_user() { script=$1; shift; su u -c "sh -s -- $*" <"$script" >/tmp/out 2>/tmp/err; echo $?; }
# alive PID: жив ли процесс (зомби не считается)
alive() { if grep -s '^State:' "/proc/$1/status" | grep -qv Z; then echo yes; else echo no; fi; }
# after_kill PID: то же после сигнала. kill возвращается раньше, чем процесс
# исчезает, поэтому завершения ждём до 5 секунд
after_kill() { tries=0; while [ "$(alive "$1")" = yes ] && [ $tries -lt 5 ]; do sleep 1; tries=$((tries + 1)); done; alive "$1"; }
# start [USER]: запустить долгий процесс и напечатать его PID
start() { if [ -n "$1" ]; then su u -c 'sleep 60 >/dev/null 2>&1 & echo $!'; else sleep 60 >/dev/null 2>&1 & echo $!; fi; }

if command -v useradd >/dev/null 2>&1; then useradd -m u; else adduser -D u; fi
mkdir -p "/srv/my app" /closed/app
echo services: > "/srv/my app/compose.yml"; echo services: > /closed/app/compose.yml
echo services: > /srv/other.yml; echo services: > /srv/secret.yml
chmod 600 /srv/secret.yml; chmod 700 /closed

echo "1. the user sees every file of the project"
expect "exit status" 0 "$(as_user $C "'/srv/my app/compose.yml' /srv/other.yml")"
expect "nothing is printed" "" "$(cat /tmp/out /tmp/err)"

echo "2. a closed file is told from a missing one"
expect "a closed file" 44 "$(as_user $C /srv/secret.yml)"
expect "a closed file after an open one" 44 "$(as_user $C "'/srv/my app/compose.yml' /srv/secret.yml")"
expect "a file in a closed folder" 44 "$(as_user $C /closed/app/compose.yml)"
expect "a missing file" 43 "$(as_user $C "'/srv/my app/compose.yml' '/srv/no thing.yml'")"
expect "is named" "/srv/no thing.yml" "$(cat /tmp/out)"
expect "a missing folder" 43 "$(as_user $C /srv/gone/deep/compose.yml)"
expect "a missing file in the root folder" 43 "$(as_user $C /compose.yml)"
expect "a relative path" 43 "$(as_user $C nothing.yml)"

echo "3. signals"
own=$(start u); foreign=$(start)
expect "an own process" "0 no" "$(as_user $S "$own" KILL) $(after_kill "$own")"
expect "a foreign process is left alone" "44 yes" "$(as_user $S "$foreign" KILL) $(alive "$foreign")"
expect "a missing process" 43 "$(as_user $S 4000000 TERM)"
kill "$foreign"

exit $failed
