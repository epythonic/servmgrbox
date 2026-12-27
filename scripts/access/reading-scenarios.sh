# Сценарии скриптов, которые только читают: overview.sh, capabilities.sh,
# container_items.sh и скрипты служб.
# Запускаются в одноразовом контейнере от root через scripts/test-access.sh.
O=/scripts/overview.sh
I=/scripts/container_items.sh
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
# Диски дописывает приложение; сам file_systems.sh проверяют disk-scenarios.sh
{ cat $O; echo patience=1; echo disks_only=yes; cat /scripts/file_systems.sh; } | sh -s >/tmp/overview 2>/tmp/err
expect "nothing in stderr" "" "$(cat /tmp/err)"
expect "every section" "profile memory uptime network cpu disks" \
  "$(sed -n 's/^__SERVMGRBOX_OVERVIEW_V1__//p' /tmp/overview | paste -s -d ' ' -)"
expect "hostname" "$(hostname)" "$(value profile hostname)"
expect "kernel" "$(uname -r)" "$(value profile kernel)"
expect "no placeholder" 0 "$(part profile | grep -ci 'unknown')"
expect "memory" 1 "$(part memory | grep -c '^MemTotal:')"
expect "the root disk" 1 "$(part disks | awk -F '\t' '$1 == "mount" && $6 == "/"' | wc -l | tr -d ' ')"
expect "uptime is a number" 1 "$(part uptime | sed -n 1p | grep -Ec '^[0-9]+$')"
expect "two readings of the processor" 2 "$(part cpu | grep -Ec '^(before|after)	[0-9]+ [0-9]+ [0-9]+ [0-9]+ [0-9]+')"
expect "processor cores" 1 "$(value cpu cores | grep -Ec '^[1-9][0-9]*$')"

echo "2. whole lists of containers, images, volumes and networks"
cat > /usr/bin/fakeall <<'FAKE'
#!/bin/sh
echo "$*" >> /tmp/asked
case "$*" in
  *'{{json .}}'*) echo 'the size of every container would be counted' >&2; exit 1 ;;
  "ps -aq"*) printf 'aa\nbb\n' ;;
  "ps -a"*) [ ! -e /tmp/closed ] || { echo 'permission denied' >&2; exit 1; }
    echo '{"ID":"aa","Names":"web","Image":"MARK end","Ports":""}'; echo '{"ID":"bb","Names":"webby","Image":"x","Ports":""}'; echo '{"ID":"cc","Names":"gone","Image":"x","Ports":""}' ;;
  "container inspect"*) [ ! -e /tmp/broken ] || { echo '{"ID":'; echo "can't evaluate field Id" >&2; exit 125; }
    for id; do case $id in aa|bb) echo "{\"ID\":\"$id\",\"State\":{\"Status\":\"running\"}}" ;; cc) missing=1 ;; esac; done
    [ -z "$missing" ] || { echo 'no such container: cc' >&2; exit 1; } ;;
  "volume ls -q"*) [ ! -e /tmp/nofilter ] || { echo 'invalid filter' >&2; exit 1; }; echo old ;;
  "volume ls"*) echo '{"Name":"db","Driver":"local"}'; echo '{"Name":"old","Driver":"local"}' ;;
  "network ls"*.Scope*) echo "can't evaluate field Scope" >&2; exit 125 ;;
  "network ls"*.Driver*) [ ! -e /tmp/podman3 ] || { echo "can't evaluate field Driver" >&2; exit 125; }; echo '{"ID":"1","Name":"podman","Driver":"bridge"}' ;;
  "network ls"*) echo '{"ID":"1","Name":"podman"}' ;;
esac
FAKE
chmod 755 /usr/bin/fakeall
rm -f /tmp/podman3
# all ARGS...: выполнить скрипт через stdin, как приложение; печатает код
all() { : > /tmp/asked; sh -s -- fakeall "$@" <$I >/tmp/out 2>/tmp/err; echo $?; }
# of NAME: строки одной части
of() { awk -v name="$1" '/^M1 / { on = ($2 == name); next } on' /tmp/out; }
expect "exit status" 0 "$(all M1 containers 10 9999)"
expect "every container" "web webby gone" "$(of items | sed 's/.*Names":"\([^"]*\).*/\1/' | paste -s -d ' ' -)"
expect "a vanished one spoils nothing" 2 "$(of states | grep -c running)"
expect "all states at once" 1 "$(grep -c '^container inspect .* aa bb cc$' /tmp/asked)"
expect "the clock of the server" 1 "$(of now | grep -Ec '^[0-9]{10}$')"
expect "nothing is cut" 0 "$(grep -c '^M1 cut$' /tmp/out)"
expect "the end is marked" "M1 end" "$(tail -1 /tmp/out)"
expect "nothing in stderr" "" "$(cat /tmp/err)"
# Строка состояния занимает 41 байт: во второй раз места уже нет.
expect "states that do not fit" 0 "$(all M1 containers 10 60)"
expect "are cut by whole lines" 1 "$(of states | grep -c running)"
expect "and it is said" 1 "$(grep -c '^M1 cut$' /tmp/out)"
expect "with the end in its place" "M1 end" "$(tail -1 /tmp/out)"
expect "not more than the limit" 0 "$(all M1 containers 2 9999)"
expect "two" 2 "$(of items | wc -l | tr -d ' ')"
expect "one by its name" 0 "$(all M1 containers 10 9999 web)"
expect "and not by a part of it" 1 "$(of items | wc -l | tr -d ' ')"
expect "one by its id" 0 "$(all M1 containers 10 9999 bb)"
expect "the right one" 1 "$(of items | grep -c webby)"
expect "none of that name" 0 "$(all M1 containers 10 9999 nobody)"
expect "is an empty list" "" "$(of items)$(of states)"
expect "containers with their labels" 0 "$(all M1 labeled 10 9999)"
expect "labels are asked of every container" 1 "$(grep -c '^container inspect .*"Labels":{{json .Config.Labels}}.* aa bb cc$' /tmp/asked)"
expect "and nothing else of its settings" 0 "$(grep -c 'Env\|{{json .Config}}' /tmp/asked)"
expect "containers of Compose projects" 0 "$(all M1 compose 10 9999)"
expect "are asked by their label" 1 "$(grep -c '^ps -a .*--filter label=com.docker.compose.project ' /tmp/asked)"
expect "with everything to name the project" 1 "$(grep -c '^container inspect .*"Labels":.*"Image":.*"ImageName":.*"Created":' /tmp/asked)"
expect "and come in the same parts" 2 "$(of states | grep -c running)"
expect "volumes" 0 "$(all M1 volumes 10 9999)"
expect "the unused one" old "$(of unused)"
touch /tmp/nofilter
expect "volumes without the answer who uses them" 0 "$(all M1 volumes 10 9999)"
expect "are still listed" 2 "$(of items | wc -l | tr -d ' ')"
expect "and not called used" 0 "$(grep -c '^M1 unused$' /tmp/out)"
rm /tmp/nofilter
expect "networks of Podman" 0 "$(all M1 networks 10 9999)"
expect "with a driver" 1 "$(of items | grep -c bridge)"
touch /tmp/podman3
expect "networks of Podman 3" 0 "$(all M1 networks 10 9999)"
expect "without it" '{"ID":"1","Name":"podman"}' "$(of items)"
rm /tmp/podman3
touch /tmp/broken
expect "states that cannot be read are a failure" 125 "$(all M1 containers 10 9999)"
expect "with its reason" 1 "$(grep -c "can't evaluate" /tmp/err)"
expect "and not an empty list" "" "$(cat /tmp/out)"
rm /tmp/broken
touch /tmp/closed
expect "a failure keeps its status" 1 "$(all M1 containers 10 9999)"
expect "and its reason" "permission denied" "$(cat /tmp/err)"
expect "and prints no list" "" "$(cat /tmp/out)"
rm /tmp/closed
expect "a wrong mark" 64 "$(all 'M 1' containers 10 9999)"
expect "a wrong limit" 64 "$(all M1 containers '1;id' 9999)"
expect "a wrong room" 64 "$(all M1 containers 10 much)"
expect "a wrong name" 64 "$(all M1 containers 10 9999 'a b')"
expect "a wrong section" 64 "$(all M1 pods 10 9999)"

echo "3. every service with its autostart"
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
A=/scripts/service_access.sh
U=/scripts/service_units.sh
D=/scripts/service_details.sh
J=/scripts/journal_access.sh
cat > /tmp/files <<'FILES'
a.service                              enabled         enabled
c-failed.service                       disabled        enabled
e@.service                             static          -
f.service                              masked          enabled
idle.service                           disabled        enabled
odd\x2dname.service                    disabled        enabled
other-name.service                     alias           -
x.socket                               enabled         enabled

12 unit files listed.
FILES
cat > /usr/bin/systemctl <<'FAKE'
#!/bin/sh
[ ! -e /tmp/broken ] || { echo 'Failed to list units: Connection refused' >&2; exit 1; }
case $1 in
  list-units) cat /tmp/units ;;
  list-unit-files) cat /tmp/files ;;
  show)
    # Автозапуск экземпляров спрашивают отдельно от остального.
    case "$*" in *LoadState*) ;; *)
      echo "$*" > /tmp/asked-states
      printf 'Id=e@1.service\nUnitFileState=enabled\n\nUnitFileState=disabled\nId=vpn@x.service\n'
      exit 0 ;;
    esac
    echo "$*" > /tmp/asked
    case "$*" in *idle.service*)
      printf 'Description=Runs = at night\nId=idle.service\nLoadState=loaded\nSubState=dead\nActiveState=inactive\n\n'
      printf 'Id=odd\\x2dname.service\nDescription=\nLoadState=loaded\nActiveState=inactive\nSubState=dead\n'
      case "$*" in *vpn@x.service*)
        printf '\nId=vpn@x.service\nDescription=VPN\nLoadState=loaded\nActiveState=inactive\nSubState=dead\n\nId=gone@x.service\nLoadState=not-found\nActiveState=inactive\nSubState=dead\n' ;;
      esac
      exit 0 ;;
    esac
    # Старый systemd не знает, как отдать время числом.
    case "$*" in *--timestamp=unix*) [ ! -e /tmp/old ] || { echo 'unrecognized option' >&2; exit 1; } ;; esac
    [ ! -e /tmp/noshow ] || { echo 'Failed to get properties' >&2; exit 4; }
    printf 'Id=a.service\nDescription=MARK journal\nActiveState=active\n' ;;
esac
FAKE
chmod 755 /usr/bin/systemctl
mkdir -p /tmp/booted; export SYSTEMD_RUN_DIR=/tmp/booted
# Дерево процессов: этот скрипт, над ним сеанс, над сеансом служба SSH.
fake_proc() {
  rm -rf /tmp/proc; mkdir -p /tmp/proc
  export PROC_DIR=/tmp/proc
}
# process PID PARENT GROUP: процесс подставного дерева
process() { mkdir -p "/tmp/proc/$1"; echo "$1 (sshd: root (x) y) S $2 $1 $1 0" > "/tmp/proc/$1/stat"; echo "$3" > "/tmp/proc/$1/cgroup"; }
# listing ARGS...: выполнить скрипт списка через stdin; печатает код
listing() { cat $A $U | sh -s -- "$@" >/tmp/out 2>/tmp/err; echo $?; }
# section NAME: строки части вывода
section() { awk -v name="$1" '/^MARK / { on = ($0 == "MARK " name); next } on' /tmp/out; }
fake_proc
expect "exit status" 0 "$(listing MARK)"
expect "nothing in stderr" "" "$(cat /tmp/err)"
expect "every part in order" "units idle files access end" "$(sed -n 's/^MARK //p' /tmp/out | paste -s -d ' ' -)"
expect "failed first, missing left out, nothing paged" "c-failed.service d-old.service a.service e@1.service f.service" "$(section units | awk '{ print $1 }' | paste -s -d ' ' -)"
expect "only the installed ones that are not loaded are asked about" '--no-pager -p Id -p Description -p LoadState -p ActiveState -p SubState -- idle.service odd\x2dname.service' "$(sed 's/^show //' /tmp/asked)"
expect "and are listed like the loaded ones" 'idle.service loaded inactive dead Runs = at night|odd\x2dname.service loaded inactive dead ' "$(section idle | paste -s -d '|' -)"
expect "the states of the unit files" 'a.service=enabled c-failed.service=disabled e@.service=static f.service=masked idle.service=disabled odd\x2dname.service=disabled other-name.service=alias e@1.service=enabled vpn@x.service=disabled' "$(section files | tr '\t' '=' | paste -s -d ' ' -)"
expect "an instance is asked about its own autostart" '--no-pager -p Id -p UnitFileState -- e@1.service' "$(sed 's/^show //' /tmp/asked-states)"
expect "an unloaded instance may be asked about" 0 "$(listing MARK vpn@x.service gone@x.service e@1.service)"
expect "a loaded one is not asked twice" '-- idle.service odd\x2dname.service vpn@x.service gone@x.service' "$(sed 's/.*SubState //' /tmp/asked)"
expect "it is listed, and the one that does not exist is not" 'idle.service odd\x2dname.service vpn@x.service' "$(section idle | awk '{ print $1 }' | paste -s -d ' ' -)"
expect "a name that looks like an option" 64 "$(listing MARK -p.service)"
expect "a name with a command" 64 "$(listing MARK 'a@$(id).service')"
expect "the listing again" 0 "$(listing MARK)"
expect "the access service is unknown outside a session" "" "$(section access)"
expect "a mark must be given" 64 "$(listing '')"
expect "and be a plain word" 64 "$(listing 'a b')"
touch /tmp/broken
expect "a failure is not an empty list" 1 "$(listing MARK)"
expect "and has a reason" "Failed to list units: Connection refused" "$(cat /tmp/err)"
expect "and prints no part" "" "$(cat /tmp/out)"
rm /tmp/broken
SYSTEMD_RUN_DIR=/tmp/not-booted
expect "a server without systemd" 0 "$(listing MARK)"
expect "prints nothing at all" "" "$(cat /tmp/out)"
SYSTEMD_RUN_DIR=/tmp/booted

echo "4. the service the connection came through"
# who: что печатает access_unit, начав с процесса 300; обход, который не кончился, назван
who() { { sed 's/access_pid=\$\$/access_pid=300/' $A; echo access_unit; } | timeout 5 sh 2>&1; [ $? -ne 124 ] || echo ENDLESS; }
fake_proc
process 300 200 '0::/user.slice/user-0.slice/session-5.scope'
process 200 100 '0::/user.slice/user-0.slice/session-5.scope'
process 100 1 '0::/system.slice/ssh.service'
expect "the service of the listening sshd" ssh.service "$(who)"
fake_proc
process 300 100 '0::/user.slice/user-0.slice/session-5.scope'
process 100 1 '0::/system.slice/system-sshd.slice/sshd@7-10.0.0.1:22.service'
expect "an instance started from a socket" 'sshd@7-10.0.0.1:22.service' "$(who)"
fake_proc
process 300 100 '0::/user.slice/user-0.slice/session-5.scope'
mkdir -p /tmp/proc/100; echo '100 (sshd) S 1 100 100 0' > /tmp/proc/100/stat
printf '12:pids:/system.slice/sshd.service\n1:name=systemd:/system.slice/sshd.service\n' > /tmp/proc/100/cgroup
expect "the first version of cgroup" sshd.service "$(who)"
fake_proc
process 300 100 '0::/user.slice/user-0.slice/user@0.service/app.slice/term.scope'
process 100 1 '0::/init.scope'
expect "no service above the session" "" "$(who)"
fake_proc
process 300 300 '0::/user.slice/session-1.scope'
expect "a process that is its own parent ends the walk" "" "$(who)"
fake_proc
expect "a process that is gone" "" "$(who)"

echo "5. one service"
# details ARGS...: выполнить скрипт сведений через stdin; печатает код
details() { cat $A $J $D | sh -s -- "$@" >/tmp/out 2>/tmp/err; echo $?; }
cat > /usr/bin/journalctl <<'FAKE'
#!/bin/sh
echo "$*" > /tmp/journal-asked
[ ! -e /tmp/nojournal ] || { echo 'No journal files were opened' >&2; exit 1; }
echo '2026-12-24T07:39:03+0000 host systemd[1]: Started a.service.'
FAKE
chmod 755 /usr/bin/journalctl
fake_proc
expect "exit status" 0 "$(details MARK a.service)"
expect "every part in order" "properties journal visibility access end" "$(sed -n 's/^MARK //p' /tmp/out | paste -s -d ' ' -)"
expect "the name comes after the options" 1 "$(grep -c -- '-- a.service$' /tmp/asked)"
expect "the time is asked as a number" 1 "$(grep -c -- '--timestamp=unix' /tmp/asked)"
expect "the journal of this service" 1 "$(grep -c -- '-u a.service -n 60' /tmp/journal-asked)"
expect "root sees the whole journal" full "$(section visibility)"
expect "a line of the journal" 1 "$(section journal | grep -c 'Started a.service')"
touch /tmp/old
expect "a systemd that cannot give the time as a number" 0 "$(details MARK a.service)"
expect "is asked without it" 0 "$(grep -c -- '--timestamp=unix' /tmp/asked)"
expect "and still answers" 1 "$(section properties | grep -c '^Id=a.service$')"
rm /tmp/old
touch /tmp/nojournal
expect "a journal that cannot be read" 0 "$(details MARK a.service)"
expect "is an empty part, not an error" "properties journal visibility access end" "$(sed -n 's/^MARK //p' /tmp/out | paste -s -d ' ' -)"
rm /tmp/nojournal /usr/bin/journalctl
expect "a server without journalctl" 0 "$(details MARK a.service)"
expect "has no journal part" "properties access end" "$(sed -n 's/^MARK //p' /tmp/out | paste -s -d ' ' -)"
touch /tmp/noshow
expect "a failure of systemctl" 4 "$(details MARK a.service)"
expect "has a reason" "Failed to get properties" "$(cat /tmp/err)"
rm /tmp/noshow
rm -f /tmp/asked
expect "a name that looks like an option" 64 "$(details MARK -p.service)"
expect "a name with a command" 64 "$(details MARK 'a;id.service')"
expect "an empty name" 64 "$(details MARK '')"
expect "never reach systemctl" 0 "$(ls /tmp/asked 2>/dev/null | wc -l | tr -d ' ')"
SYSTEMD_RUN_DIR=/tmp/not-booted
expect "a server without systemd" 0 "$(details MARK a.service)"
expect "prints nothing at all" "" "$(cat /tmp/out)"
unset PROC_DIR

echo "6. what the server has"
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

echo "7. files of Compose projects"
F=/scripts/compose_files.sh
mkdir -p "/srv/my shop" /srv/a/b/c/d/e/f /srv/web/node_modules/x /opt/tool "/root/closed" 2>/dev/null
touch "/srv/my shop/compose.yml" "/srv/my shop/docker-compose.prod.yml" /srv/a/compose.yaml /srv/a/b/c/d/e/f/compose.yml /srv/web/node_modules/x/compose.yml /opt/tool/my-Compose.YML /srv/a/other.yml
chmod 700 /root/closed; touch /root/closed/compose.yml
files() { HOME=${home:-/root} PATH=${slow:+$slow:}$PATH sh -s -- "$@" <$F >/tmp/out 2>/tmp/err; echo $?; }
expect "exit status" 0 "$(files M1 100 20)"
expect "every file, without the folders of dependencies" "/opt/tool/my-Compose.YML|/root/closed/compose.yml|/srv/a/compose.yaml|/srv/my shop/compose.yml|/srv/my shop/docker-compose.prod.yml" \
  "$(of files | sort | paste -s -d '|' -)"
expect "the folders that were searched" "/root /opt /srv" "$(of roots | grep -v /var/www | paste -s -d ' ' -)"
expect "the search is finished" "M1 done" "$(tail -1 /tmp/out)"
expect "nothing in stderr" "" "$(cat /tmp/err)"
expect "not more than the limit" 0 "$(files M1 2 20)"
expect "two" 2 "$(of files | wc -l | tr -d ' ')"
home=/srv
expect "a home inside another folder" 0 "$(files M1 100 20)"
expect "is searched once" 1 "$(of roots | grep -c '^/srv$')"
home=
mkdir -p /tmp/slow
cat > /tmp/slow/timeout <<'FAKE'
#!/bin/sh
echo /srv/first/compose.yml
exit 124
FAKE
chmod 755 /tmp/slow/timeout
slow=/tmp/slow
expect "a search that ran out of time" 0 "$(files M1 100 1)"
expect "keeps what it found" /srv/first/compose.yml "$(of files)"
expect "and does not call itself finished" 0 "$(grep -c '^M1 done$' /tmp/out)"
slow=
expect "a wrong limit" 64 "$(files M1 'x' 20)"
expect "a wrong mark" 64 "$(files 'M 1' 10 20)"

echo "8. the program and the images of Compose projects"
mkdir -p /tmp/tools
# tool NAME BODY: подставная программа
tool() { printf '#!/bin/sh\n%s\n' "$2" >"/tmp/tools/$1"; chmod 755 "/tmp/tools/$1"; }
program() { PATH=/tmp/tools:$PATH sh -s -- "$1" </scripts/compose_program.sh; }
images() { PATH=/tmp/tools:$PATH sh -s -- "$@" </scripts/compose_images.sh >/tmp/out 2>/tmp/err; echo $?; }
expect "nothing is installed" "" "$(program docker)"
tool docker 'case "$*" in --version) echo "Docker version 29" ;; "compose version") exit 0 ;; esac'
tool podman-compose ''
expect "the plugin of Docker" plugin "$(program docker)"
expect "containers of Podman are not managed through Docker" podman "$(program podman)"
tool docker '[ "$1" != compose ] || exit 1; echo "Docker version 20"'
expect "podman-compose does not manage Docker" "" "$(program docker)"
tool docker-compose ''
expect "the separate program" standalone "$(program docker)"
tool docker 'echo "podman version 5"'
expect "Podman under the name of docker" podman "$(program docker)"
rm /tmp/tools/podman-compose
expect "nor is Docker used for Podman" "" "$(program podman)"
tool docker 'case "$1 $6" in "image nginx:1") echo sha256:aaa ;; "image "*) echo "No such image" >&2; exit 1 ;; esac'
expect "images are read" 0 "$(images docker gone:1 nginx:1)"
expect "a missing one leaves its line empty" "|sha256:aaa" "$(paste -s -d '|' /tmp/out)"
tool docker 'echo "cannot connect" >&2; exit 1'
expect "a daemon that does not answer is not a missing image" 1 "$(images docker nginx:1)"
expect "and its message is kept" "cannot connect" "$(cat /tmp/err)"

exit $failed
