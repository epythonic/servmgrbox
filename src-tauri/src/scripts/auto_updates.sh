# Ставит ли APT обновления сам. Решает не скрипт, а auto_updates.rs: здесь только
# факты.
#
# Не запускается сам: его текст стоит после package_common.sh и перед
# security_state.sh или auto_updates_state.sh, а у скрипта есть функция part.
# Ничего не меняет, root не нужен.
#
# auto_updates печатает части:
#
#   auto-program    есть, если установлена программа unattended-upgrade
#   auto-settings   действующие значения, а не записанные в одном из файлов: по
#                   строке «ИМЯ=ЗНАЧЕНИЕ», незаданное отсутствует
#   auto-rules      что программе разрешено: по строке «ИМЯ=ЗНАЧЕНИЕ» на каждый
#                   источник и каждое имя пакета в её настройках
#   auto-distro     имя и выпуск системы, которые она подставляет в правила
#   auto-sources    источники исправлений, по строке из fix_targets. Эти три
#                   части есть, только если программа установлена
#   auto-timer      имя таймера systemd и слова is-active и is-enabled о нём, по
#                   строке на таймер; без systemd — «cron yes», «cron no» или
#                   «cron missing»
#   auto-last-run   когда расписание последний раз закончило без ошибок, в
#                   секундах Unix; нет, если такого не было
#
# FAKE_ROOT — корень для сценариев, на сервере он пуст.

# setting NAME: действующее значение настройки APT; ничего, если она не задана
setting() {
  value=
  eval "$(apt-config shell value "$1" 2>/dev/null)"
  printf '%s' "$value"
}

# cron_works: запустит ли cron ежедневное задание APT там, где нет systemd
cron_works() {
  if [ ! -x "${FAKE_ROOT:-}/etc/cron.daily/apt-compat" ]; then echo missing; return; fi
  for name in /proc/[0-9]*/comm; do
    case $(cat "$name" 2>/dev/null) in cron | crond) echo yes; return ;; esac
  done
  echo no
}

# auto_updates: части, перечисленные выше
auto_updates() {
  if command -v unattended-upgrade >/dev/null 2>&1; then
    part auto-program
    part auto-rules
    apt-config dump --format '%f=%v%n' 2>/dev/null | grep -i '^Unattended-Upgrade::\(Allowed-Origins\|Origins-Pattern\|Package-Blacklist\|Package-Whitelist\)::'
    part auto-distro
    lsb_release -i -s 2>/dev/null
    lsb_release -c -s 2>/dev/null
    part auto-sources
    fix_targets
  fi
  part auto-settings
  for name in APT::Periodic::Enable APT::Periodic::Update-Package-Lists APT::Periodic::Unattended-Upgrade \
    Unattended-Upgrade::Automatic-Reboot Unattended-Upgrade::Automatic-Reboot-Time; do
    value=$(setting "$name")
    [ -z "$value" ] || printf '%s=%s\n' "$name" "$value"
  done
  part auto-timer
  if [ -d "${FAKE_ROOT:-}/run/systemd/system" ]; then
    for timer in apt-daily.timer apt-daily-upgrade.timer; do
      printf '%s %s %s\n' "$timer" "$(systemctl is-active "$timer" 2>/dev/null)" "$(systemctl is-enabled "$timer" 2>/dev/null)"
    done
  else
    echo "cron $(cron_works)"
  fi
  if [ -e "${FAKE_ROOT:-}/var/lib/apt/periodic/upgrade-stamp" ]; then
    part auto-last-run
    stat -c %Y "${FAKE_ROOT:-}/var/lib/apt/periodic/upgrade-stamp"
  fi
}
