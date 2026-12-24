# Удаление учётной записи Linux с проверкой её домашнего каталога.
#
#   plan NAME                      показать, что будет удалено; ничего не меняет
#   delete NAME UID HOME yes|no    удалить запись; yes — стереть и каталог HOME
#
# Каталог стирает сам скрипт, а не `userdel -r`: BusyBox не проверяет владельца
# каталога, а userdel стирает и вложенный каталог другого пользователя.
#
# stdout режима plan: строки «uid N», «home PATH», «system yes|no» и
# «erase yes» либо «erase no ПРИЧИНА».
# Коды выхода: 0 готово; 10 запись не та, что была показана; 11 такой записи
# нет; 12 отказ, ничего не изменено (причина в stderr); 13 запись удалена, а
# каталог остался (причина в stderr).
# Скрипт рассчитан на root, POSIX sh, BusyBox и GNU coreutils.
umask 077
PATH=$PATH:/usr/sbin:/sbin
mode=$1
name=$2

# refuse MESSAGE: отказаться, ничего не изменив
refuse() { printf '%s\n' "$1" >&2; exit 12; }

# entry: строка локальной учётной записи; пусто, если её нет
entry() { NAME=$name awk -F: '$1 == ENVIRON["NAME"] { print; exit }' /etc/passwd; }

# all_accounts: все записи, включая сетевые, если их видно через getent
all_accounts() {
  if command -v getent >/dev/null 2>&1; then getent passwd; else cat /etc/passwd; fi
}

# limit KEY DEFAULT: граница UID обычных пользователей
limit() {
  value=$(KEY=$1 awk '$1 == ENVIRON["KEY"] { v = $2 } END { print v }' /etc/login.defs 2>/dev/null)
  case $value in ''|*[!0-9]*) value=$2 ;; esac
  printf '%s\n' "$value"
}

# is_system: UID вне диапазона обычных пользователей
is_system() { [ "$uid" -lt "$(limit UID_MIN 1000)" ] || [ "$uid" -gt "$(limit UID_MAX 60000)" ]; }

# has_mount: каталог — точка монтирования или содержит её. Пробелы в
# /proc/self/mounts записаны как \040.
has_mount() {
  DIR=$home awk '
    { path = $2
      gsub(/\\040/, " ", path); gsub(/\\011/, "\t", path); gsub(/\\134/, "\\", path)
      if (path == ENVIRON["DIR"] || index(path, ENVIRON["DIR"] "/") == 1) found = 1 }
    END { exit !found }' /proc/self/mounts
}

# shared_with: имя другой записи, чей домашний каталог совпадает с этим, лежит
# внутри него или содержит его. Корень не считается: его указывают служебным
# записям, у которых каталога нет.
shared_with() {
  all_accounts | while IFS=: read -r other _ _ _ _ other_home _; do
    [ "$other" != "$name" ] || continue
    [ -n "$other_home" ] || continue
    real=$(cd -P -- "$other_home" 2>/dev/null && pwd -P) || real=${other_home%/}
    [ -n "$real" ] && [ "$real" != / ] || continue
    case "$real/" in "$home"/*) printf '%s\n' "$other"; break ;; esac
    case "$home/" in "$real"/*) printf '%s\n' "$other"; break ;; esac
  done
}

# why_kept: причина, по которой каталог стирать нельзя; пусто, если можно
why_kept() {
  case $home in
    /*/*) ;;
    *) echo "it is not a folder inside another folder"; return ;;
  esac
  if [ -L "$home" ]; then echo "it is a symbolic link"; return; fi
  if [ ! -e "$home" ]; then echo "it does not exist"; return; fi
  if [ ! -d "$home" ]; then echo "it is not a folder"; return; fi
  if [ "$(cd -P -- "$home" 2>/dev/null && pwd -P)" != "$home" ]; then
    echo "its path leads through a symbolic link"; return
  fi
  case $home in
    /bin/*|/boot/*|/dev/*|/etc/*|/lib*/*|/proc/*|/root/*|/run/*|/sbin/*|/sys/*|/usr/*)
      echo "it is a system folder"; return ;;
  esac
  if [ "$(stat -c %u -- "$home" 2>/dev/null)" != "$uid" ]; then
    echo "it does not belong to this user"; return
  fi
  if [ ! -r /proc/self/mounts ]; then echo "mount points cannot be checked on this server"; return; fi
  if has_mount; then echo "a file system is mounted there"; return; fi
  other=$(shared_with)
  if [ -n "$other" ]; then echo "it is shared with the home folder of $other"; return; fi
}

# is_busy: есть ли процессы этого пользователя
is_busy() {
  cat /proc/[0-9]*/status 2>/dev/null |
    OWNER=$uid awk '$1 == "Uid:" { for (i = 2; i <= 5; i++) if ($i == ENVIRON["OWNER"]) found = 1 } END { exit !found }'
}

line=$(entry)
if [ -z "$line" ]; then
  printf 'There is no local account named %s\n' "$name" >&2
  exit 11
fi
uid=$(printf '%s\n' "$line" | cut -d: -f3)
home=$(printf '%s\n' "$line" | cut -d: -f6)
case $uid in ''|*[!0-9]*) refuse "The account $name has no valid UID" ;; esac

if [ "$mode" = plan ]; then
  printf 'uid %s\nhome %s\n' "$uid" "$home"
  if is_system; then echo "system yes"; else echo "system no"; fi
  reason=$(why_kept)
  if [ -n "$reason" ]; then printf 'erase no %s\n' "$reason"; else echo "erase yes"; fi
  exit 0
fi

[ "$mode" = delete ] || refuse "Unknown mode"
erase=$5
if [ "$uid" != "$3" ] || [ "$home" != "$4" ]; then
  echo "The account changed on the server" >&2
  exit 10
fi
[ "$uid" -ne 0 ] || refuse "An account with UID 0 cannot be deleted"
! is_system || refuse "$name is a system account; remove the package that created it instead"
if [ "$erase" = yes ]; then
  reason=$(why_kept)
  [ -z "$reason" ] || refuse "The home folder $home cannot be erased: $reason"
fi
! is_busy || refuse "$name still has running processes. Stop them first."

if command -v userdel >/dev/null 2>&1; then
  message=$(userdel "$name" 2>&1)
elif command -v deluser >/dev/null 2>&1; then
  message=$(deluser "$name" 2>&1)
else
  refuse "Deleting a user requires userdel or deluser"
fi
# Код выхода у этих программ разный; решает то, осталась ли запись.
[ -z "$(entry)" ] || refuse "${message:-The account could not be deleted}"
[ "$erase" = yes ] || exit 0

# Проверка повторяется: за время удаления каталог могли подменить.
reason=$(why_kept)
if [ -n "$reason" ]; then
  printf '%s\n' "$reason" >&2
  exit 13
fi
if ! message=$(rm -rf -- "$home" 2>&1) || [ -e "$home" ]; then
  printf '%s\n' "${message:-it could not be erased completely}" | head -n 1 >&2
  exit 13
fi
exit 0
