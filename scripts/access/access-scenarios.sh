# Сценарии compose_probe.sh: он выясняет права до действия. Запускаются в
# одноразовом контейнере от root через scripts/test-access.sh; проверяемый
# скрипт идёт от пользователя `u`.
C=/scripts/compose_probe.sh
failed=0
export LC_ALL=C
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s: %s\n' "$1" "$2"; failed=1; }
# expect NAME WANTED ACTUAL: сравнить ожидаемое с полученным
expect() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "wanted [$2], got [$3]"; fi; }
# as_user SCRIPT ARGS...: выполнить скрипт от `u` через stdin, как приложение;
# печатает код выхода, stderr остаётся в /tmp/err
as_user() { script=$1; shift; su u -c "sh -s -- $*" <"$script" >/tmp/out 2>/tmp/err; echo $?; }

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

exit $failed
