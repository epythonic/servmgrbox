# Поиск файлов Compose в домашней папке, /opt, /srv и /var/www.
#
#   MARK LIMIT SECONDS
#
# LIMIT — сколько файлов напечатать не больше, SECONDS — срок поиска. MARK —
# случайное слово из букв и цифр: им начинаются строки, которые делят вывод.
#
#   MARK roots   папки, в которых искали
#   MARK files   полные пути файлов
#   MARK done    поиск дошёл до конца; без этой части он прерван по сроку
#
# Саму программу Compose не запускает и ничего не меняет. Папки зависимостей и
# служебные папки пропускаются: проектов в них нет, а файлов — тысячи. Скрипт
# рассчитан на POSIX sh.
mark=$1
limit=$2
seconds=$3
case "$mark" in ''|*[!A-Za-z0-9]*) echo 'Invalid mark' >&2; exit 64 ;; esac
case "$limit$seconds" in ''|*[!0-9]*) echo 'Invalid limit' >&2; exit 64 ;; esac

set --
for root in "$HOME" /opt /srv /var/www; do
  # Домашняя папка бывает одной из остальных или корнем.
  case $root in ''|/) continue ;; esac
  for known; do [ "$known" != "$root" ] || continue 2; done
  [ ! -d "$root" ] || set -- "$@" "$root"
done
printf '%s roots\n' "$mark"
for root; do printf '%s\n' "$root"; done
printf '%s files\n' "$mark"
[ $# -gt 0 ] || { printf '%s done\n' "$mark"; exit 0; }

guard=
if command -v timeout >/dev/null 2>&1; then guard="timeout $seconds"; fi
# Код 124 — поиск прерван по сроку. Остальные ненулевые значат, что в часть
# папок пользователя не пустили: это обычное дело. Код проходит мимо конвейера
# отдельным каналом.
exec 4>&1
code=$( { {
  $guard find "$@" -maxdepth 6 \( -name node_modules -o -name .git -o -name .cache \) -prune -o \
    -type f \( -iname '*compose*.yml' -o -iname '*compose*.yaml' \) ! -name '*
*' -print 2>/dev/null
  echo $? >&3
} | awk -v limit="$limit" '!seen[$0]++ && ++n <= limit' >&4; } 3>&1 )
case $code in 124|143) ;; *) printf '%s done\n' "$mark" ;; esac
