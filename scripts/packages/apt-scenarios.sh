# Сценарии скриптов пакетов на APT. Идут от root в одноразовом контейнере с
# местным репозиторием (make-apt-repo.sh) через scripts/test-packages.sh.
. /scenarios/common.sh
export DEBIAN_FRONTEND=noninteractive
# snapshot: состояние пакетов, отметок и настроек
snapshot() { cat /var/lib/dpkg/status /var/lib/apt/extended_states 2>/dev/null | sha256sum; }
# installed NAME: версия установленного пакета или «none»
installed() { dpkg-query -W -f='${db:Status-Abbrev}${Version}' "$1" 2>/dev/null | sed -n 's/^[ih]i //p' | grep . || echo none; }
# quiet COMMAND...: выполнить молча
quiet() { "$@" > /dev/null 2>&1; }

quiet apt-get -y install pt-app=1.0 pt-lib=1.0 pt-grow=1.0 pt-held=1.0 pt-ess pt-prot
quiet apt-mark hold pt-held
quiet apt-mark auto pt-lib

echo "1. the state read by an ordinary user"
state
expect "manager" apt "$(section manager /tmp/state)"
expect "nobody works" idle "$(section work /tmp/state)"
expect "an installed package" "1.0 ii" "$(row pt-app)"
expect "a held package" "1.0 hi" "$(row pt-held)"
has_line "the description keeps its dash" "pt-app	all	1.0	ii 	Test package - with a dash" /tmp/state
expect "upgrades" "pt-app pt-grow pt-held pt-lib" "$(section upgrades /tmp/state | sed -n 's|/.*upgradable from.*||p' | paste -s -d ' ' -)"
expect "the date of the lists is a number" "" "$(section lists /tmp/state | tr -d 0-9)"
expect "nothing is interrupted" "" "$(grep '^MM interrupted' /tmp/state)"
expect "nothing asks for a reboot" "" "$(grep '^MM reboot' /tmp/state)"
touch -d '2 days ago' /var/lib/apt/lists/partial /var/lib/apt/lists; state; old=$(section lists /tmp/state)
quiet apt-get update; state
expect "a refresh moves the date" yes "$([ "$(section lists /tmp/state)" -gt "$old" ] && echo yes)"
touch /run/reboot-required; state
expect "a reboot is asked for" "MM reboot-flag" "$(grep '^MM reboot' /tmp/state)"
rm /run/reboot-required

echo "2. a plan names everything and changes nothing"
before=$(snapshot)
expect "a removal takes the dependent package" "Remv pt-app [1.0];Remv pt-lib [1.0]" "$(plan remove pt-lib)"
expect "an installation pushes a package out" "Inst pt-foe (1.0 localhost [all]);Remv pt-app [1.0]" "$(plan install pt-foe)"
expect "an upgrade brings what it needs" "Inst pt-app [1.0] (2.0 localhost [all]);Inst pt-extra (1.0 localhost [all]);Inst pt-grow [1.0] (2.0 localhost [all]);Inst pt-lib [1.0] (2.0 localhost [all])" "$(plan upgrade-all)"
expect "a name that ends with a sign" "Inst pt-c++ (1.0 localhost [all])" "$(plan install pt-c++)"
expect "an action hidden in a name is seen in the plan" "Remv pt-app [1.0]" "$(plan install pt-app-)"
expect "a missing package" "" "$(plan install no-such)"
expect "its code" 100 "$(section code /tmp/plan)"
expect "it is unknown" "" "$(grep '^MM known' /tmp/plan)"
expect "a parameter instead of a name" "" "$(plan install -y)"
expect "nothing has changed" "$before" "$(snapshot)"
script search > /tmp/run.sh
expect "a search" "pt-c++ - Test package - with a dash" "$(sh -s -- 'pt-c\+\+' < /tmp/run.sh)"
script details > /tmp/run.sh
expect "details" "Homepage: https://example.com/pt-lib" "$(sh -s -- pt-lib < /tmp/run.sh | grep Homepage)"

echo "3. what must not be removed is named"
plan remove pt-ess > /dev/null; section guard /tmp/plan > /tmp/guard
has_line "essential" "essential pt-ess" /tmp/guard
has_line "protected" "essential pt-prot" /tmp/guard
has_line "the package manager" "manager dpkg" /tmp/guard
has_line "the SSH server" "sshd openssh-server" /tmp/guard
script plan > /tmp/run.sh
su -s /bin/sh nobody -c 'SHELL=/bin/bash sh -s -- MM remove pt-app < /tmp/run.sh' > /tmp/plan
has_line "the login shell" "shell bash" /tmp/plan
has_line "sudo of an ordinary user" "sudo sudo" /tmp/plan
su -s /bin/sh nobody -c 'SHELL=/opt/own-shell sh -s -- MM remove pt-app < /tmp/run.sh' > /tmp/plan
has_line "a shell of no package" "shell ?" /tmp/plan

plan_over sshd.pam remove pt-app; section guard /tmp/plan > /tmp/guard
has_line "a server of another name is not taken for the plain one" "sshd ?" /tmp/guard

echo "4. a change that is refused does nothing"
before=$(snapshot)
expect "another plan" 12 "$(echo 'Remv pt-lib [1.0]' | change remove pt-lib)"
expect "its reason" "refused changed pt-lib" "$(cat /tmp/change)"
expect "an empty plan is another plan too" 12 "$(change remove pt-lib < /dev/null)"
expect "nothing has changed" "$before" "$(snapshot)"

echo "5. an upgrade of one package"
echo color=green > /etc/pt-lib/main.conf
expect "the change" 0 "$(agreed upgrade pt-lib)"
expect "the new version" 2.0 "$(installed pt-lib)"
expect "it is still a dependency" pt-lib "$(apt-mark showauto pt-lib)"
expect "the edited settings stay" color=green "$(cat /etc/pt-lib/main.conf)"
expect "the new settings are named" /etc/pt-lib/main.conf.dpkg-dist "$(section settings /tmp/change)"
expect "the other package is not touched" 1.0 "$(installed pt-app)"
agreed upgrade pt-held > /dev/null
expect "a held package stays" 1.0 "$(installed pt-held)"
expect "old new settings are not named again" "" "$(section settings /tmp/change)"

echo "6. an upgrade of everything"
expect "the change" "0 0" "$(agreed upgrade-all) $(section code /tmp/change)"
expect "versions" "2.0 2.0 1.0 1.0" "$(installed pt-app) $(installed pt-grow) $(installed pt-extra) $(installed pt-held)"

echo "7. installation and removal"
expect "a replacement" 0 "$(agreed install pt-foe)"
expect "one instead of the other" "1.0 none" "$(installed pt-foe) $(installed pt-app)"
expect "a removal" 0 "$(agreed remove pt-lib)"; state
expect "settings that stay are not an installed package" "2.0 rc" "$(row pt-lib)"

echo "8. a package that cannot start"
expect "the script still answers" "0 100" "$(agreed install pt-bad) $(section code /tmp/change)"; state
expect "it is left half configured" "1.0 iF" "$(row pt-bad)"
expect "another package is installed all the same" "100 1.0" "$(agreed install pt-app > /dev/null; section code /tmp/change) $(installed pt-c++ | sed 's/none/1.0/')"
touch /etc/pt-allow
expect "the work is finished" "0 0" "$(agreed finish) $(section code /tmp/change)"
expect "it is configured" 1.0 "$(installed pt-bad)"

echo 'APT::Get::Purge "true";' > /etc/apt/apt.conf.d/99purge
quiet apt-get -y purge pt-foe; quiet apt-get -y install pt-app
expect "a full removal in the settings" "Inst pt-foe (1.0 localhost [all]);Purg pt-app [2.0]" "$(plan install pt-foe)"
expect "does not get in the way" "0 none 1.0" "$(change install pt-foe < /tmp/shown) $(installed pt-app) $(installed pt-foe)"
rm /etc/apt/apt.conf.d/99purge

echo "9. the server is busy"
# Чужой замок на другом диске, файл под тем же номером. Папка архивов и /dev/shm —
# два временных диска, номера на обоих идут подряд с начала (test-packages.sh).
cat > /tmp/lock.pl <<'PERL'
use Fcntl ':flock';
$| = 1;
my $wanted = (stat "/var/cache/apt/archives/lock")[1] or die;
while (1) {
  open my $file, ">", "/dev/shm/taken" or die;
  my $number = (stat $file)[1];
  if ($number == $wanted) { flock $file, LOCK_EX; print "same\n"; sleep 60; exit }
  if ($number > $wanted) { print "passed\n"; exit }
  close $file; unlink "/dev/shm/taken";
}
PERL
perl /tmp/lock.pl > /tmp/lock & locker=$!
tries=0; while [ ! -s /tmp/lock ] && [ $tries -lt 60 ]; do sleep 0.5; tries=$((tries + 1)); done
expect "a file with the same number is locked" same "$(cat /tmp/lock)"; state
expect "a foreign lock is not the manager" idle "$(section work /tmp/state)"
kill "$locker"; rm -f /dev/shm/taken /tmp/lock /tmp/lock.pl
(quiet apt-get -y install pt-slow) &
sleep 3; state
expect "the program is named" "busy apt-get" "$(section work /tmp/state)"
before=$(installed pt-c++); plan install pt-c++ > /dev/null
expect "a change is refused" 12 "$(change install pt-c++ < /tmp/shown)"
expect "its reason" "refused busy apt-get" "$(cat /tmp/change)"
expect "nothing is installed" "$before" "$(installed pt-c++)"
script refresh > /tmp/refresh.sh; sh /tmp/refresh.sh > /tmp/out 2>&1
expect "a refresh is refused" "12 refused busy apt-get" "$? $(cat /tmp/out)"

echo "10. dpkg killed in the middle"
for pid in $(ls /proc | grep '^[0-9]*$'); do
  case $(tr '\0' ' ' 2>/dev/null < "/proc/$pid/cmdline") in *apt-get*|*dpkg*--configure*|*postinst*) kill -9 "$pid" ;; esac 2>/dev/null
done
sleep 1; state
expect "nobody works" idle "$(section work /tmp/state)"
expect "the interruption is seen" "MM interrupted" "$(grep '^MM interrupted' /tmp/state)"
plan install pt-c++ > /dev/null
expect "a change is refused" 12 "$(change install pt-c++ < /tmp/shown)"
expect "its reason" "refused interrupted " "$(cat /tmp/change)"
expect "the work is finished" 0 "$(agreed finish)"; state
expect "the slow package is configured" "1.0 ii" "$(row pt-slow)"
expect "nothing is interrupted" "" "$(grep '^MM interrupted' /tmp/state)"

touch /etc/pt-half-slow
(quiet apt-get -y install pt-half) &
sleep 3; pkill -9 -x dpkg; pkill -9 -x apt-get; sleep 1; rm /etc/pt-half-slow
state
expect "unpacking is cut" "1.0 iHR" "$(row pt-half)"
# Недораспакованный новый пакет APT установленным не считает.
expect "the plan names it" "Inst pt-half (1.0 localhost [all])" "$(plan finish)"
expect "the work is finished" "0 0" "$(change finish < /tmp/shown) $(section code /tmp/change)"; state
expect "the package is whole" "1.0 ii" "$(row pt-half)"

echo "11. repositories"
echo 'deb [trusted=yes] http://127.0.0.1:9/debian x main' > /etc/apt/sources.list.d/dead.list
sh /tmp/refresh.sh > /tmp/out 2>&1; expect "an unreachable one is not a success" 1 $?
echo 'deb broken' > /etc/apt/sources.list.d/dead.list; state
expect "a broken description is a failure" yes "$(section failed /tmp/state | grep -q Malformed && echo yes)"
rm /etc/apt/sources.list.d/dead.list
sh /tmp/refresh.sh > /tmp/out 2>&1; expect "a refresh" 0 $?
rm -r /var/lib/apt/lists; mkdir -p /var/lib/apt/lists/partial; state
expect "no lists" missing "$(section lists /tmp/state)"
expect "no traces are left" "" "$(ls /tmp | grep servmgrbox)"

. /scenarios/cleanup-scenarios.sh

echo "C2. downloaded files of APT"
sh /tmp/refresh.sh > /tmp/out 2>&1
# lists: списки пакетов, которые прочитал APT
lists() { ls /var/lib/apt/lists | grep Packages | sort; }
clean sizes
expect "the manager" apt "$(section manager /tmp/clean)"
dd if=/dev/zero of=/var/cache/apt/archives/pt-old_1.0_all.deb bs=1024 count=2000 2>/dev/null
clean sizes
expect "their size" yes "$([ "$(section packages /tmp/clean)" -ge 2000 ] && echo yes)"
before_lists=$(lists)
expect "there are lists" yes "$([ -n "$before_lists" ] && echo yes)"
clean run packages
expect "they are removed" "before N;after N;code 0" "$(answer)"
expect "the space is back" yes "$([ $(($(size before) - $(size after))) -ge 2000 ] && echo yes)"
expect "the lists stay" "$before_lists" "$(lists)"
expect "the packages stay" "1.0 ii" "$(state; row pt-half)"
dd if=/dev/zero of=/var/cache/apt/archives/pt-old_1.0_all.deb bs=1024 count=20 2>/dev/null
perl -e 'use Fcntl ":flock"; open F, ">", "/var/lib/dpkg/lock-frontend"; flock F, LOCK_EX or die; sleep 20' & holder=$!
sleep 1; clean run packages
expect "a busy manager is left alone" "refused busy perl" "$(answer)"
expect "nothing is removed" yes "$([ -e /var/cache/apt/archives/pt-old_1.0_all.deb ] && echo yes)"
kill $holder

. /scenarios/security-scenarios.sh

exit $failed
