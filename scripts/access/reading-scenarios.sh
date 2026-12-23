# Сценарии скриптов, которые только читают: overview.sh и container_list.sh.
# Запускаются в одноразовом контейнере от root через scripts/test-access.sh.
O=/scripts/overview.sh
L=/scripts/container_list.sh
failed=0
export LC_ALL=C
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s: %s\n' "$1" "$2"; failed=1; }
# expect NAME WANTED ACTUAL: сравнить ожидаемое с полученным
expect() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "wanted [$2], got [$3]"; fi; }
# part NAME: раздел обзора
part() { awk -v name="$1" '/^__SERVMGRBOX_OVERVIEW_V1__/ { on = ($0 == "__SERVMGRBOX_OVERVIEW_V1__" name); next } on' /tmp/overview; }
# value SECTION KEY: значение строки «ключ, табуляция, значение»
value() { part "$1" | awk -F '\t' -v key="$2" '$1 == key { print $2; exit }'; }

echo "1. the overview"
sh -s <$O >/tmp/overview 2>/tmp/err
expect "nothing in stderr" "" "$(cat /tmp/err)"
expect "every section" "profile capabilities memory storage uptime network cpu" \
  "$(sed -n 's/^__SERVMGRBOX_OVERVIEW_V1__//p' /tmp/overview | paste -s -d ' ' -)"
expect "hostname" "$(hostname)" "$(value profile hostname)"
if [ -e /etc/alpine-release ]; then manager=apk; tools=BusyBox; else manager=apt-get; tools=GNU; fi
expect "package manager" $manager "$(value capabilities packageManager)"
expect "coreutils" $tools "$(value capabilities coreutils)"
expect "root" true "$(value capabilities root)"
expect "memory" 1 "$(part memory | grep -c '^MemTotal:')"
expect "the root disk" 1 "$(part storage | awk '$6 == "/"' | wc -l | tr -d ' ')"
expect "uptime is a number" 1 "$(part uptime | sed -n 1p | grep -Ec '^[0-9]+$')"
expect "two readings of the processor" 2 "$(part cpu | grep -Ec '^(before|after)	[0-9]+ [0-9]+ [0-9]+ [0-9]+ [0-9]+')"
expect "processor cores" 1 "$(value cpu cores | grep -Ec '^[1-9][0-9]*$')"

echo "2. pages of containers"
# Подставная программа отдаёт четыре контейнера и запоминает, чью нагрузку
# спросили.
cat > /usr/bin/fake <<'FAKE'
#!/bin/sh
case $1 in
  ps) for i in 1 2 3 4; do echo "{\"ID\":\"id$i\",\"Names\":\"web$i\"}"; done ;;
  volume) echo 'no volumes here' >&2; exit 7 ;;
  network) : ;;
  stats) shift 4; echo "$*" > /tmp/asked; echo '{"ID":"id1"}' ;;
esac
FAKE
chmod 755 /usr/bin/fake
# list ARGS...: выполнить скрипт через stdin, как приложение; печатает код
list() { sh -s -- "$@" <$L >/tmp/out 2>/tmp/err; echo $?; }
expect "exit status" 0 "$(list fake containers 0 2)"
expect "one more than asked" "web1 web2 web3" "$(sed -n 's/.*Names":"\([^"]*\).*/\1/p' /tmp/out | paste -s -d ' ' -)"
expect "load of the page only" "id1 id2" "$(cat /tmp/asked)"
expect "load after its marker" '{"ID":"id1"}' "$(sed -n '/^__SERVMGRBOX_DOCKER_STATS_V1__$/,$p' /tmp/out | sed -n 2p)"
expect "the next page" 0 "$(list fake containers 3 2)"
expect "has the rest" web4 "$(sed -n 's/.*Names":"\([^"]*\).*/\1/p' /tmp/out)"
expect "an empty list" 0 "$(list fake networks 0 2)"
expect "has both markers" 2 "$(grep -c '^__SERVMGRBOX_DOCKER_' /tmp/out)"
expect "a failure keeps its status" 7 "$(list fake volumes 0 2)"
expect "and its reason" "no volumes here" "$(cat /tmp/err)"
expect "an unknown section" 64 "$(list fake pods 0 2)"
expect "bounds that are not numbers" 64 "$(list fake containers '0;id' 2)"

exit $failed
