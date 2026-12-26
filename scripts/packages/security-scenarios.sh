# Сценарии исправлений безопасности: отметки, план только из исправлений,
# security_state.sh, auto_updates.sh, auto_updates_owner.sh и замена файла от
# root. Подключается в конце apt-scenarios.sh и apk-scenarios.sh, поэтому
# функции берёт из common.sh.

# security [NAME=VALUE]: состояние защиты от обычного пользователя, ответ в
# /tmp/security; FAKE_ROOT задаётся первым параметром
security() {
  cat "$S/package_common.sh" "$S/package_upgrades.sh" "$S/auto_updates.sh" "$S/reboot_need.sh" "$S/security_state.sh" > /tmp/run.sh
  su -s /bin/sh nobody -c "$1 sh -s -- MM < /tmp/run.sh" > /tmp/security 2>/tmp/err
}
# joined PART: строки части через «;»
joined() { section "$1" /tmp/security | paste -s -d ';' -; }

echo "S1. what the release says about its support"
rm -rf /srv/fake; mkdir -p /srv/fake/etc /srv/fake/usr/share/distro-info
printf 'ID=almalinux\nPRETTY_NAME="AlmaLinux 9.9"\nSUPPORT_END=2032-06-01\n' > /srv/fake/etc/os-release
security FAKE_ROOT=/srv/fake
expect "the release" "almalinux;AlmaLinux 9.9" "$(joined release)"
expect "its last day" 2032-06-01 "$(joined support-end)"
expect "there is no table" "" "$(grep '^MM support$' /tmp/security)"
printf 'ID=debian\nVERSION_CODENAME=bookworm\nPRETTY_NAME="Debian 12"\n' > /srv/fake/etc/os-release
printf 'version,codename,series,created,release,eol,eol-lts\n12,Bookworm,bookworm,2021-08-14,2023-06-10,2026-07-11,2028-06-30\n13,Trixie,trixie,2023-06-10,2025-08-09,2028-08-09,2030-06-30\n' > /srv/fake/usr/share/distro-info/debian.csv
security FAKE_ROOT=/srv/fake
expect "the row of the release" "version,codename,series,created,release,eol,eol-lts;12,Bookworm,bookworm,2021-08-14,2023-06-10,2026-07-11,2028-06-30" "$(joined support)"
expect "no day of its own" "" "$(grep '^MM support-end' /tmp/security)"
rm /srv/fake/etc/os-release; security FAKE_ROOT=/srv/fake
expect "an unknown release breaks nothing" yes "$(grep -q '^MM kernel-running' /tmp/security && echo yes)"
[ "$(section manager /tmp/security)" = apt ] || return 0

echo "S2. fixes are found under newer versions"
quiet apt-get -y install pt-fix=1.0 pt-only=1.0 pt-break=1.0 pt-rival
quiet apt-mark auto pt-only
security
expect "all three are fixes" "pt-break;pt-fix;pt-only" "$(joined fixes)"
state
expect "the packages section says the same" "pt-break;pt-fix;pt-only" "$(section fixes /tmp/state | paste -s -d ';' -)"
expect "its source is loaded" yes "$([ "$(joined sources)" -gt 1700000000 ] && echo yes)"
quiet apt-get -y install pt-fix=1.1
security
expect "an installed fix is not waiting" "pt-break;pt-only" "$(joined fixes)"
expect "though an upgrade is" yes "$(section upgrades /tmp/security | grep -q '^pt-fix/.* 2.0 ' && echo yes)"
quiet apt-get -y --allow-downgrades install pt-fix=1.0 pt-pin=1.0
security
expect "a fix that is offered" "pt-break;pt-fix;pt-only;pt-pin" "$(joined fixes)"
printf 'Package: pt-pin\nPin: release n=test-security\nPin-Priority: 50\n\nPackage: pt-only\nPin: release n=test-security\nPin-Priority: 1001\n' > /etc/apt/preferences.d/pins
security
expect "a fix that the settings do not let in is not one" "pt-break;pt-fix;pt-only" "$(joined fixes)"
expect "though an older version is offered" yes "$(section upgrades /tmp/security | grep -q '^pt-pin/.* 1.1 ' && echo yes)"
rm /etc/apt/preferences.d/pins
quiet apt-get -y remove pt-pin

echo "S3. only fixes are installed"
quiet apt-get -y --allow-downgrades install pt-app=1.0 pt-lib=1.0
expect "the plan" "Inst pt-fix [1.0] (2.0 localhost [all]);Inst pt-only [1.0] (1.1 Test-Security:stable-security [all])" "$(plan upgrade-security)"
quiet apt-mark hold pt-fix
expect "a held one stays" "Inst pt-only [1.0] (1.1 Test-Security:stable-security [all])" "$(plan upgrade-security)"
expect "it is named as held" yes "$(security; section held /tmp/security | grep -qx pt-fix && echo yes)"
quiet apt-mark unhold pt-fix
expect "another plan" 12 "$(change upgrade-security < /tmp/shown)"
expect "its reason" "refused changed " "$(cat /tmp/change)"
expect "the change" "0 0" "$(agreed upgrade-security) $(section code /tmp/change)"
expect "the fixes are installed" "2.0 1.1" "$(installed pt-fix) $(installed pt-only)"
expect "the one that needs a removal is not" "1.0 1.0" "$(installed pt-break) $(installed pt-rival)"
expect "other upgrades wait" "1.0 1.0" "$(installed pt-app) $(installed pt-lib)"
expect "a dependency stays a dependency" pt-only "$(apt-mark showauto pt-only)"
expect "nothing more to install" "" "$(plan upgrade-security)"
expect "an empty plan is not a failure" 0 "$(section code /tmp/plan)"
quiet apt-get -y --allow-downgrades install pt-only=1.0
quiet dpkg --force-depends -r pt-lib
expect "APT refuses to upgrade" "" "$(plan upgrade-security)"
expect "its refusal is not an empty plan" 100 "$(section code /tmp/plan)"
expect "and it is told" yes "$(section answer /tmp/plan | grep -qi 'unmet dependencies' && echo yes)"
expect "nothing is changed then" "12 refused changed " "$(change upgrade-security < /dev/null) $(cat /tmp/change)"
expect "the fix still waits" 1.0 "$(installed pt-only)"
quiet apt-get -y install pt-lib=1.0

echo "S4. where fixes come from"
sed -i '/fixes/d' /etc/apt/sources.list
security
expect "a source that is not configured" "" "$(joined sources)"
expect "though its lists are still there" yes "$(ls /var/lib/apt/lists | grep -q security && echo yes)"
echo "deb [trusted=yes] file:/srv/fixes stable-security main" >> /etc/apt/sources.list
release=/srv/fixes/dists/stable-security/Release
cp $release /tmp/release; sed -i 's/^Date: .*/Date: Sat, 12 Sep 2026 09:27:08 +0000/' $release
# Выпуск старше уже загруженного APT не берёт: это защита от подмены.
rm /var/lib/apt/lists/_srv_fixes*
sh /tmp/refresh.sh > /tmp/out 2>&1; security
expect "the day it changed" 1789205228 "$(joined sources)"
cp /tmp/release $release

echo "S5. automatic upgrades"
settings=/etc/apt/apt.conf.d
rm -f $settings/docker-disable-periodic-update $settings/20auto-upgrades
security
expect "nothing is set" "" "$(joined auto-settings)"
expect "there is no program" "" "$(grep '^MM auto-program' /tmp/security)"
expect "cron does not run" "cron no" "$(joined auto-timer)"
expect "nothing has run" "" "$(grep '^MM auto-last-run' /tmp/security)"
printf '#!/bin/sh\n' > /usr/bin/unattended-upgrade; chmod 755 /usr/bin/unattended-upgrade
printf 'APT::Periodic::Update-Package-Lists "1";\nAPT::Periodic::Unattended-Upgrade "1";\n' > $settings/20auto-upgrades
printf 'Unattended-Upgrade { Automatic-Reboot "true"; Automatic-Reboot-Time "02:00"; };\n' > $settings/50unattended-upgrades
touch /var/lib/apt/periodic/upgrade-stamp 2>/dev/null || { mkdir -p /var/lib/apt/periodic; touch /var/lib/apt/periodic/upgrade-stamp; }
security
expect "the program" "MM auto-program" "$(grep '^MM auto-program' /tmp/security)"
expect "the settings" "APT::Periodic::Update-Package-Lists=1;APT::Periodic::Unattended-Upgrade=1;Unattended-Upgrade::Automatic-Reboot=true;Unattended-Upgrade::Automatic-Reboot-Time=02:00" "$(joined auto-settings)"
expect "the source of fixes" "stable-security|Test|stable-security|test-security|Test-Security|main" "$(joined auto-sources | cut -d '|' -f 3-8)"
expect "nothing is allowed yet" "" "$(joined auto-rules)"
printf 'Unattended-Upgrade::Origins-Pattern { "label=Test-Security"; "o=a\\,b"; };\nUnattended-Upgrade::Package-Blacklist { "linux-"; };\nUnattended-Upgrade::Allowed-Origins:: "Old:old";\n' > $settings/51rules
echo '#clear Unattended-Upgrade::Allowed-Origins;' > $settings/52clear
security
expect "what the program is allowed" 'Unattended-Upgrade::Origins-Pattern::=label=Test-Security;Unattended-Upgrade::Origins-Pattern::=o=a\,b;Unattended-Upgrade::Package-Blacklist::=linux-' "$(joined auto-rules)"
rm $settings/51rules $settings/52clear
expect "the last run" "" "$(joined auto-last-run | tr -d 0-9)"
echo 'APT { Periodic { Unattended-Upgrade "0"; }; };' > $settings/99local
security
expect "a later file wins" yes "$(joined auto-settings | grep -q 'Unattended-Upgrade=0' && echo yes)"
# owner NAME: какой файл определяет значение
owner() { su -s /bin/sh nobody -c "sh -s -- $1 < $S/auto_updates_owner.sh"; }
expect "it is named" $settings/99local "$(owner APT::Periodic::Unattended-Upgrade)"
for copy in 99local.bak 99local.dpkg-old 99z~ 99z+; do cp $settings/99local "$settings/$copy"; done
expect "a copy that APT skips is not" $settings/99local "$(owner APT::Periodic::Unattended-Upgrade)"
cp $settings/99local $settings/99z.conf
expect "a file with the ending of settings is" $settings/99z.conf "$(owner APT::Periodic::Unattended-Upgrade)"
rm $settings/99local.* $settings/99z*
expect "another value has another owner" $settings/20auto-upgrades "$(owner APT::Periodic::Update-Package-Lists)"
expect "a value that is not set" "" "$(owner APT::Periodic::Enable)"
rm $settings/99local
mkdir -p /srv/fake/run/systemd/system
printf '#!/bin/sh\ncase $1-$2 in is-active-apt-daily.timer) echo active ;; is-enabled-apt-daily.timer) echo enabled ;; is-active-*) echo inactive; exit 3 ;; *) echo masked; exit 1 ;; esac\n' > /usr/local/bin/systemctl
chmod 755 /usr/local/bin/systemctl
security FAKE_ROOT=/srv/fake
expect "the timers" "apt-daily.timer active enabled;apt-daily-upgrade.timer inactive masked" "$(joined auto-timer)"
rm /usr/local/bin/systemctl

echo "S6. a file of root is replaced"
cat "$S/stage_upload.sh" "$S/replace_file.sh" > /tmp/replace.sh
target=$settings/20auto-upgrades
# replace CONTENTS EXPECT: заменить файл настроек; печатает код и ответ
replace() {
  printf '%s\n' "$1" > /tmp/contents
  sh /tmp/replace.sh "$target" "$2" "sha256:$(sha256sum < /tmp/contents | cut -d ' ' -f 1)" 644 < /tmp/contents 2>/tmp/err | paste -s -d ' ' -
}
# left: что осталось в папке настроек после замены
left() { ls -A $settings | grep servmgrbox; }
chmod 640 "$target"
expect "the file it was" replaced "$(replace '// new' "$(sha256sum < $target | cut -d ' ' -f 1)")"
expect "its contents" "// new" "$(cat $target)"
expect "its rights stay" 640 "$(stat -c %a $target)"
expect "another file is refused" "$(sha256sum < $target | cut -d ' ' -f 1)" "$(replace '// other' "$(printf x | sha256sum | cut -d ' ' -f 1)")"
expect "it stays" "// new" "$(cat $target)"
rm "$target"
expect "a new file" replaced "$(replace '// first' absent)"
expect "its rights" 644 "$(stat -c %a $target)"
expect "a file that appeared is not lost" exists "$(replace '// second' absent)"
expect "it stays" "// first" "$(cat $target)"
expect "nothing is left behind" "" "$(left)"
mkdir -p /srv/theirs; chown nobody /srv/theirs; target=/srv/theirs/file
expect "a directory of another user" "" "$(replace '// x' absent)"
expect "nothing is written there" "" "$(ls -A /srv/theirs)"
rm -r /srv/fake /srv/theirs /usr/bin/unattended-upgrade $settings/20auto-upgrades $settings/50unattended-upgrades
