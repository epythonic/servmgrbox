# Общее для скриптов перезагрузки: разговор с logind, который держит срок.
#
# Не запускается сам: его текст стоит перед power_state.sh и power_change.sh, а
# перед ним — package_common.sh.
# Рассчитан на POSIX sh, BusyBox и GNU.
LC_ALL=C
PATH=$PATH:/usr/sbin:/sbin
export LC_ALL PATH

# logind VERB ARGUMENTS...: вызов logind через D-Bus. Срок назначается так, а не
# программой shutdown: без D-Bus та отвечает кодом 0 и перезагружает сразу, а
# этот вызов возвращает ошибку и ничего не делает.
logind() {
  verb=$1
  shift
  timeout 10 busctl "$verb" org.freedesktop.login1 /org/freedesktop/login1 org.freedesktop.login1.Manager "$@"
}

# has_systemd: работает ли systemd. Одной программы systemctl мало.
has_systemd() { command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; }

# planned: назначенное словами logind — `(st) "reboot" ВРЕМЯ`, время в
# микросекундах. Если ничего не назначено, вид пуст. Код не ноль — узнать не
# удалось.
planned() { logind get-property ScheduledShutdown 2>/dev/null; }

# package_work: занят ли менеджер пакетов — «idle», «busy ПРОГРАММА» или
# «unknown». Замки APT и apk известны, остальные узнаются по имени процесса.
package_work() {
  case $manager in
    '') echo idle ;;
    apt | apk) work ;;
    *)
      busy=$(cat /proc/[0-9]*/comm 2>/dev/null | grep -xE 'dnf|dnf5|yum|rpm|zypper|pacman' | head -n 1)
      echo "${busy:+busy }${busy:-idle}"
      ;;
  esac
}
