# Сценарии скриптов, которые только читают: overview.sh, capabilities.sh,
# container_list.sh и service_list.sh.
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
expect "every section" "profile memory storage images uptime network cpu" \
  "$(sed -n 's/^__SERVMGRBOX_OVERVIEW_V1__//p' /tmp/overview | paste -s -d ' ' -)"
expect "hostname" "$(hostname)" "$(value profile hostname)"
expect "kernel" "$(uname -r)" "$(value profile kernel)"
expect "no placeholder" 0 "$(part profile | grep -ci 'unknown')"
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
  --version) echo 'Docker version 29.10.1, build abc' ;;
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

echo "3. Podman, also under the name of docker"
# Ответы сняты с Podman 4.3: `{{json .}}` даёт многострочный список, .State —
# текст о времени работы, а области у сетей нет.
cat > /usr/bin/fakepod <<'FAKE'
#!/bin/sh
case "$1 $*" in
  # Podman называет себя именем, под которым его вызвали.
  "--version "*) echo "$(cat /tmp/podman-name) version 4.3.1"; exit ;;
  *'{{json .}}'*) printf '[\n  {\n    "Names": [\n      "web"\n    ]\n  }\n]\n'; exit ;;
  *.Scope*) echo "can't evaluate field Scope" >&2; exit 125 ;;
  "network "*.Driver*) [ ! -e /tmp/podman3 ] || { echo "can't evaluate field Driver" >&2; exit 125; } ;;
esac
case "$1 $*" in
  "ps "*'"State":{{json .ListContainer.State}}'*) echo '{"ID":"b1b68fe3e386","Names":"web","Image":"localhost/x:1","State":"running","Status":"Up 2 seconds ago","Ports":""}' ;;
  "image "*.Repository*) echo '{"ID":"f63cf54575f9","Repository":"localhost/x","Tag":"1","Size":"1.85 MB","CreatedSince":"2 seconds ago"}' ;;
  "volume "*.Driver*) echo '{"Name":"data","Driver":"local"}' ;;
  "network "*.Driver*) echo '{"ID":"2f259bab93aa","Name":"podman","Driver":"bridge"}' ;;
  "network "*.Name*) echo '{"ID":"2f259bab93aa","Name":"podman"}' ;;
  "stats "*b1b68fe3e386) echo 'Error: container state improper' >&2; exit 125 ;;
  "stats "*.CPUPerc*) echo '{"ID":"b1b68fe3e386","CPUPerc":"1.50%"}' ;;
  *) echo "unexpected: $*" >&2; exit 1 ;;
esac
FAKE
chmod 755 /usr/bin/fakepod
echo podman > /tmp/podman-name
# items: строки между маркерами
items() { sed '1d;/^__SERVMGRBOX_DOCKER_STATS_V1__$/,$d' /tmp/out; }
for section in containers:web images:localhost/x volumes:data networks:podman; do
  expect "${section%:*}" 0 "$(list fakepod "${section%:*}" 0 5)"
  expect "one line with the name" 1 "$(items | grep -c "\"${section#*:}\"")"
done
list fakepod containers 0 5 >/tmp/code
expect "the state is a state" 1 "$(items | grep -c '"State":"running"')"
expect "load is asked without ids" '{"ID":"b1b68fe3e386","CPUPerc":"1.50%"}' "$(tail -1 /tmp/out)"

echo docker > /tmp/podman-name
expect "a link named docker" 0 "$(list fakepod containers 0 5)"
expect "is still Podman" 1 "$(items | grep -c '"State":"running"')"
touch /tmp/podman3
expect "networks of Podman 3" 0 "$(list fakepod networks 0 5)"
expect "come without a driver" '{"ID":"2f259bab93aa","Name":"podman"}' "$(items)"
expect "and without a message" "" "$(cat /tmp/err)"

echo "4. services"
V=/scripts/service_list.sh
# Строки systemd 252 и знаки, которые ставят другие версии. Одна служба упала,
# и файла её больше нет.
cat > /tmp/units <<'UNITS'
  a.service          loaded    active   running First service
● b-gone.service     not-found inactive dead    b-gone.service
× c-failed.service   loaded    failed   failed  Broken - service
* d-old.service      not-found failed   failed  d-old.service
  e@1.service        loaded    inactive dead    Fifth
  f.service          loaded    active   exited  Sixth
UNITS
cat > /usr/bin/systemctl <<'FAKE'
#!/bin/sh
[ ! -e /tmp/broken ] || { echo 'Failed to list units: Connection refused' >&2; exit 1; }
cat /tmp/units
FAKE
chmod 755 /usr/bin/systemctl
mkdir -p /tmp/booted; export SYSTEMD_RUN_DIR=/tmp/booted
# units ARGS...: выполнить скрипт через stdin; печатает код
units() { sh -s -- "$@" <$V >/tmp/out 2>/tmp/err; echo $?; }
# names: имена служб одной строкой
names() { awk '{ print $1 }' /tmp/out | paste -s -d ' ' -; }
expect "exit status" 0 "$(units 0 100)"
expect "failed first, missing left out" "c-failed.service d-old.service a.service e@1.service f.service" "$(names)"
expect "the line is kept" "loaded    failed   failed  Broken - service" "$(sed -n '1s/^[^ ]* *//p' /tmp/out)"
expect "one more than asked" 0 "$(units 0 2)"
expect "tells there is more" "c-failed.service d-old.service a.service" "$(names)"
expect "the last page" 0 "$(units 4 2)"
expect "has nothing after it" f.service "$(names)"
expect "bounds that are not numbers" 64 "$(units '0;id' 2)"
expect "a missing bound" 64 "$(units 0 '')"
touch /tmp/broken
expect "a failure is not an empty list" 1 "$(units 0 100)"
expect "and has a reason" "Failed to list units: Connection refused" "$(cat /tmp/err)"
SYSTEMD_RUN_DIR=/tmp/not-booted
expect "a server without systemd" 0 "$(units 0 100)"
expect "has no services" "" "$(cat /tmp/out)"

echo "5. what the server has"
C=/scripts/capabilities.sh
# has KEY: значение строки «ключ, табуляция, значение» в пробе
has() { awk -F '\t' -v key="$1" '$1 == key { print $2; exit }' /tmp/has; }
# probe: выполнить пробу через stdin, как приложение; печатает код
probe() { sh -s <$C >/tmp/has 2>/tmp/err; echo $?; }
expect "exit status" 0 "$(probe)"
expect "nothing in stderr" "" "$(cat /tmp/err)"
expect "every line has a key and a value" 0 "$(grep -v '^$' /tmp/has | grep -vc '	')"
if [ -e /etc/alpine-release ]; then manager=apk; tools=BusyBox; system='Alpine Linux'; else manager=apt-get; tools=GNU; system='Debian'; fi
expect "package manager" $manager "$(has packageManager)"
expect "coreutils" $tools "$(has coreutils)"
expect "root" true "$(has root)"
expect "architecture" "$(uname -m)" "$(has architecture)"
expect "the system is named" 1 "$(has distro | grep -c "^$system")"
# Подставной systemctl из сценария 4 лежит в PATH, но systemd не запущен.
expect "systemctl alone is not systemd" 0 "$(grep -c '^command	systemctl$' /tmp/has)"
mkdir -p /run/systemd/system
expect "exit status with systemd" 0 "$(probe)"
expect "a running systemd is found" 1 "$(grep -c '^command	systemctl$' /tmp/has)"
rmdir /run/systemd/system
# Сервер без описания системы.
mv /etc/os-release /etc/os-release.kept
[ ! -e /usr/lib/os-release ] || mv /usr/lib/os-release /usr/lib/os-release.kept
expect "exit status without os-release" 0 "$(probe)"
expect "the kernel names the system" "$(uname -s)" "$(has distro)"
expect "the rest is still read" $manager "$(has packageManager)"
# Испорченное описание: незакрытая кавычка и exit не обрывают пробу.
printf 'NAME="broken\n' >/etc/os-release
expect "exit status with a broken os-release" 0 "$(probe)"
expect "nothing in stderr about it" "" "$(cat /tmp/err)"
expect "the kernel names the system then" "$(uname -s)" "$(has distro)"
expect "the rest is read in spite of it" $manager "$(has packageManager)"
printf 'exit 3\n' >/etc/os-release
expect "an os-release that exits does not stop the probe" "0 $manager" "$(probe) $(has packageManager)"

exit $failed
