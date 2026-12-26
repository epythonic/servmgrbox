# Сценарии скриптов пакетов на apk. Идут от root в одноразовом контейнере с
# местными репозиториями (make-apk-repo.sh) через scripts/test-packages.sh.
. /scenarios/common.sh
# snapshot: база установленных пакетов и список того, что просил администратор
snapshot() { cat /lib/apk/db/installed /etc/apk/world | sha256sum; }
# installed NAME: версия установленного пакета или «none»
installed() { awk -v name="$1" '/^P:/ { found = substr($0, 3) == name } /^V:/ && found { print substr($0, 3); exit }' /lib/apk/db/installed | grep . || echo none; }

apk add --quiet pt-app pt-grow pt-held
echo /srv/pt/new >> /etc/apk/repositories
apk update --quiet
sed -i 's/^pt-held$/pt-held=1.0-r0/' /etc/apk/world

echo "1. the state read by an ordinary user"
state
expect "manager" apk "$(section manager /tmp/state)"
expect "nobody works" idle "$(section work /tmp/state)"
expect "an installed package" "1.0-r0" "$(row pt-app)"
expect "the description keeps its dash" "Test package - with a dash" "$(section installed /tmp/state | awk -F '\t' '$1 == "pt-app" { print $5 }')"
expect "upgrades" "pt-app-2.0-r0 pt-grow-2.0-r0 pt-held-2.0-r0 pt-lib-2.0-r0" "$(section upgrades /tmp/state | sed -n 's/ .*upgradable from.*//p' | paste -s -d ' ' -)"
expect "a pinned package" pt-held "$(section held /tmp/state)"
held_by() { sed -i '/^pt-held/d' /etc/apk/world; echo "pt-held$1" >> /etc/apk/world; state; section held /tmp/state; }
expect "a lower bound does not pin" "" "$(held_by '>=1.0')$(held_by '>1')"
expect "a bound above the new version does not pin" "" "$(held_by '<9')$(held_by '~2')"
expect "a bound below the new version pins" "pt-held pt-held" "$(held_by '<2') $(held_by '~1.0')"
held_by =1.0-r0 > /dev/null
expect "the date of the lists is a number" "" "$(section lists /tmp/state | tr -d 0-9)"

echo "2. a plan names everything and changes nothing"
before=$(snapshot)
# apk 3 при этом предлагает обновить оставшийся пакет.
expect "a needed package stays" "" "$(plan remove pt-lib | grep Purging)"
expect "and the answer says who needs it" yes "$(section answer /tmp/plan | grep -q 'pt-lib: pt-app' && echo yes)"
expect "a removal takes what nobody needs" "Purging pt-app (1.0-r0);Purging pt-lib (1.0-r0)" "$(plan remove pt-app)"
expect "a conflict" "" "$(plan install pt-foe)"
expect "an upgrade brings what it needs" "Installing pt-extra (1.0-r0);Upgrading pt-app (1.0-r0 -> 2.0-r0);Upgrading pt-grow (1.0-r0 -> 2.0-r0);Upgrading pt-lib (1.0-r0 -> 2.0-r0)" "$(plan upgrade-all)"
expect "a name that ends with a sign" "Installing pt-c++ (1.0-r0)" "$(plan install pt-c++)"
expect "a missing package" "" "$(plan install no-such)"
expect "its code" 1 "$(section code /tmp/plan)"
expect "it is unknown" "" "$(grep '^MM known' /tmp/plan)"
expect "nothing has changed" "$before" "$(snapshot)"
script search > /tmp/run.sh
expect "a search" "pt-c++-1.0-r0 - Test package - with a dash" "$(sh -s -- 'c++' < /tmp/run.sh)"
script details > /tmp/run.sh
expect "details" "https://example.com/pt-app" "$(sh -s -- pt-app < /tmp/run.sh | grep -m1 example)"
plan install pt-c++ > /dev/null

echo "3. what must not be removed is named"
section guard /tmp/plan > /tmp/guard
has_line "the C library" "essential musl" /tmp/guard
has_line "the package manager" "manager apk-tools" /tmp/guard
has_line "the SSH server" "sshd openssh-server" /tmp/guard
has_line "sudo of an ordinary user" "sudo sudo" /tmp/guard
no_line "the login shell has an owner" "^shell ?" /tmp/guard
# Чей он, база не знает: файл положили мимо apk.
plan_over sshd.pam remove pt-app; section guard /tmp/plan > /tmp/guard
has_line "the SSH server with PAM is not taken for the plain one" "sshd ?" /tmp/guard

echo "4. a change that is refused does nothing"
before=$(snapshot)
expect "another plan" 12 "$(echo 'Purging pt-app (1.0-r0)' | change remove pt-app)"
expect "its reason" "refused changed pt-app" "$(cat /tmp/change)"
expect "nothing has changed" "$before" "$(snapshot)"

echo "5. an upgrade of one package"
echo color=green > /etc/pt-lib/main.conf
expect "the change" "0 0" "$(agreed upgrade pt-lib) $(section code /tmp/change)"
expect "the new version" 2.0-r0 "$(installed pt-lib)"
expect "it is still a dependency" "" "$(grep '^pt-lib' /etc/apk/world)"
expect "the edited settings stay" color=green "$(cat /etc/pt-lib/main.conf)"
expect "the new settings are named" /etc/pt-lib/main.conf.apk-new "$(section settings /tmp/change)"

echo "6. an upgrade of everything"
expect "the change" "0 0" "$(agreed upgrade-all) $(section code /tmp/change)"
expect "versions" "2.0-r0 2.0-r0 1.0-r0 1.0-r0" "$(installed pt-app) $(installed pt-grow) $(installed pt-extra) $(installed pt-held)"
expect "old new settings are not named again" "" "$(section settings /tmp/change)"

echo "7. installation and removal"
expect "a removal" "0 none none" "$(agreed remove pt-app) $(installed pt-app) $(installed pt-lib)"
expect "an installation" "0 1.0-r0" "$(agreed install pt-foe) $(installed pt-foe)"

echo "8. a package that cannot start"
expect "the script still answers" 0 "$(agreed install pt-bad)"; state
expect "the package is marked" "1.0-r0 s" "$(row pt-bad)"
expect "it is installed again" "Reinstalling pt-bad (1.0-r0)" "$(plan finish)"
# Упавший сценарий apk при этом не повторяет, а пометку снимает.
expect "the work is finished" 0 "$(change finish < /tmp/shown)"; state
expect "its script is not run" "" "$(grep 'cannot start' /tmp/change)"
expect "the mark is gone" "1.0-r0" "$(row pt-bad)"

echo "9. the server is busy"
(apk add pt-slow > /dev/null 2>&1) &
sleep 3; state
expect "the program is named" "busy apk" "$(section work /tmp/state)"
plan install pt-c++ > /dev/null
expect "a change is refused" 12 "$(change install pt-c++ < /tmp/shown)"
expect "its reason" "refused busy apk" "$(cat /tmp/change)"
script refresh > /tmp/refresh.sh; sh /tmp/refresh.sh > /tmp/out 2>&1
expect "a refresh is refused" "12 refused busy apk" "$? $(cat /tmp/out)"
wait
expect "nothing else is installed" none "$(installed pt-c++)"

echo "10. repositories"
echo http://127.0.0.1:9/x >> /etc/apk/repositories
sh /tmp/refresh.sh > /tmp/out 2>&1; expect "an unreachable one is not a success" 1 $?
sed -i '/127.0.0.1/d' /etc/apk/repositories
sh /tmp/refresh.sh > /tmp/out 2>&1; expect "a refresh" 0 $?
expect "no traces are left" "" "$(ls /tmp | grep servmgrbox)"

. /scenarios/cleanup-scenarios.sh

echo "C2. downloaded files of apk"
rm -rf /etc/apk/cache
clean sizes
expect "the manager" apk "$(section manager /tmp/clean)"
expect "without a cache there is nothing to clean" "" "$(grep 'MM packages' /tmp/clean)"
clean run packages
expect "and a cleanup says so" "refused absent" "$(answer)"
mkdir -p /srv/cache; ln -s /srv/cache /etc/apk/cache
dd if=/dev/zero of=/srv/cache/pt-app-0.1-r0.12345678.apk bs=1024 count=500 2>/dev/null
clean sizes
expect "a cache behind a link is measured" yes "$([ "$(section packages /tmp/clean)" -ge 500 ] && echo yes)"
clean run packages
expect "old files are removed" "before N;after N;code 0" "$(answer)"
expect "the old version is gone" no "$([ -e /srv/cache/pt-app-0.1-r0.12345678.apk ] && echo yes || echo no)"

. /scenarios/security-scenarios.sh

echo "S2. apk does not tell what fixes vulnerabilities"
security
expect "the manager" apk "$(section manager /tmp/security)"
expect "no marks" "" "$(grep '^MM fixes\|^MM sources\|^MM auto' /tmp/security)"
expect "a plan of fixes" "" "$(plan upgrade-security)"
expect "its refusal" "Unsupported package manager or action" "$(cat /tmp/err)"

exit $failed
