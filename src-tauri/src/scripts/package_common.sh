# Общее для скриптов пакетов: какой менеджер на сервере, занят ли он, прервана
# ли прошлая работа и что сделает изменение.
#
# Не запускается сам: его текст стоит перед package_state.sh, package_plan.sh,
# package_change.sh и package_refresh.sh. Ничего не меняет, root не нужен.
# Рассчитан на POSIX sh, BusyBox и GNU.
LC_ALL=C
PATH=$PATH:/usr/sbin:/sbin
export LC_ALL PATH

# has COMMAND: есть ли такая программа
has() { command -v "$1" >/dev/null 2>&1; }

# Тот же порядок, что в capabilities.sh.
manager=
for word in apt-get dnf yum zypper pacman apk; do
  if has "$word"; then manager=$word; break; fi
done
[ "$manager" != apt-get ] || manager=apt

# База установленных пакетов apk: в новых версиях Alpine она переезжает в /usr.
apk_base=/lib/apk/db
[ -e "$apk_base/installed" ] || apk_base=/usr/lib/apk/db

# lock_files: файлы, которые менеджер держит запертыми, пока работает
lock_files() {
  case $manager in
    apt) printf '%s\n' /var/lib/dpkg/lock-frontend /var/lib/dpkg/lock /var/cache/apt/archives/lock /var/lib/apt/lists/lock ;;
    apk) printf '%s\n' "$apk_base/lock" ;;
  esac
}

# device FILE: устройство файла тем же словом, каким его называет /proc/locks.
# Не через stat: на btrfs он называет другое, а mountinfo — то же, что ядро.
# Ничего, если узнать не удалось.
device() {
  FILE=$(readlink -f "$1") awk '
    {
      point = $5
      if (point != "/") point = point "/"
      if (index(ENVIRON["FILE"], point) == 1 && length(point) >= longest) {
        longest = length(point)
        split($3, number, ":")
        found = sprintf("%02x:%02x", number[1], number[2])
      }
    }
    END { print found }
  ' /proc/self/mountinfo 2>/dev/null
}

# work: «idle», «busy ПРОГРАММА» или «unknown», если ядро не показывает замки.
# Сам замок не трогает: даже проба помешала бы менеджеру, который начинает.
work() {
  if [ ! -r /proc/locks ]; then echo unknown; return; fi
  for file in $(lock_files); do
    [ -e "$file" ] || continue
    inode=$(stat -c %i "$file" 2>/dev/null) || continue
    # Строки со стрелкой — те, кто ждёт замка, а не держит его. Одного номера
    # файла мало: на другом диске под ним лежит чужой файл.
    holder=$(INODE=$inode DEVICE=$(device "$file") awk '
      $2 != "->" {
        split($6, part, ":")
        if (part[3] == ENVIRON["INODE"] && (ENVIRON["DEVICE"] == "" || part[1] ":" part[2] == ENVIRON["DEVICE"])) { print $5; exit }
      }
    ' /proc/locks)
    [ -n "$holder" ] || continue
    echo "busy $(cat "/proc/$holder/comm" 2>/dev/null)"
    return
  done
  echo idle
}

# interrupted: остались ли следы оборванной работы dpkg. Они есть и во время
# обычной работы, поэтому спрашивать надо у свободного менеджера.
interrupted() {
  [ "$manager" = apt ] || return 1
  for file in /var/lib/dpkg/updates/[0-9]*; do [ ! -e "$file" ] || return 0; done
  return 1
}

# damaged: пакеты, распаковка которых оборвалась. Сам менеджер их не чинит:
# `apt-get -f install` проходит мимо с кодом 0, нужна повторная установка.
damaged() {
  dpkg-query -W -f='${db:Status-Abbrev} ${binary:Package}\n' 2>/dev/null | sed -n 's/^..R //p'
}

# simulate KIND [NAME]: план менеджера своими словами. Код — код менеджера.
#   install, upgrade, remove — о пакете NAME; upgrade-all; finish
simulate() {
  case $manager-$1 in
    apt-install) apt-get -s install -- "$2" ;;
    apt-upgrade) apt-get -s install --only-upgrade -- "$2" ;;
    apt-remove) apt-get -s remove -- "$2" ;;
    apt-upgrade-all) apt-get -s --with-new-pkgs upgrade ;;
    apt-finish)
      # Имена пакетов пробелов не содержат.
      set -- $(damaged)
      if [ $# -eq 0 ]; then apt-get -s -f install; else apt-get -s -f install --reinstall -- "$@"; fi
      ;;
    apk-install) apk add -s -- "$2" ;;
    apk-upgrade) apk upgrade -s -- "$2" ;;
    apk-remove) apk del -s -- "$2" ;;
    apk-upgrade-all) apk upgrade -s ;;
    apk-finish) apk fix -s ;;
    *) echo "Unsupported package manager or action" >&2; return 2 ;;
  esac
}

# plan_lines: оставить из ответа менеджера только изменения, в одном порядке.
# Эти строки видит пользователь, и с ними же сверяется изменение.
plan_lines() {
  case $manager in
    apt) grep -E '^(Inst|Remv|Purg) ' ;;
    apk) sed -n 's|^( *[0-9]*/[0-9]*) \([A-Z][a-z]* .*\)|\1|p' ;;
  esac | sort
}
