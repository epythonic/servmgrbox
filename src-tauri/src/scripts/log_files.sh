# Перечисляет файлы журналов в /var/log: свежие первыми.
#
#   LIMIT
#
# Ответ — строки «слово, табуляция, …»:
#
#   file  размер в байтах, время изменения (секунды), `yes` или `no` — может ли
#         этот пользователь читать файл, путь
#   closed  есть папки, в которые этот пользователь войти не может
#   more    файлов больше предела, показаны самые свежие
#
# Архивы и двоичные файлы (учёт входов, журнал systemd) не перечисляются: текстом
# они не читаются. Имя с переводом строки пропускается: оно подделало бы строку
# ответа. Нет папки — код 3. Ничего не меняет. Рассчитан на POSIX sh, BusyBox и GNU.
limit=$1
root=${LOG_ROOT:-/var/log}
[ -d "$root" ] || exit 3
export LC_ALL=C
tab=$(printf '\t')

{
  # Папка может быть ссылкой, поэтому обход начинается изнутри неё.
  find "$root/." -maxdepth 4 \
    \( -name journal -o -path "$root/./sysstat" -o -path "$root/./sa" \) -prune -o \
    \( -type f -o -type l \) \
    ! -name '*
*' \
    ! -name 'wtmp*' ! -name 'btmp*' ! -name 'lastlog*' ! -name 'faillog*' ! -name 'tallylog*' \
    ! -name '*.gz' ! -name '*.xz' ! -name '*.bz2' ! -name '*.zst' ! -name '*.lz4' ! -name '*.zip' ! -name '*.tgz' \
    ! -name '*.journal' ! -name '*.journal~' ! -name '*.db' \
    -exec stat -L -c "%F$tab%s$tab%Y$tab%n" {} + 2>/dev/null
  # Кода 1 достаточно и одной закрытой папки.
  find "$root/." -maxdepth 4 -type d ! -name journal -exec sh -c '
    for folder; do if [ ! -r "$folder" ] || [ ! -x "$folder" ]; then echo closed; fi; done' sh {} + 2>/dev/null
} | {
  closed=
  while IFS= read -r line; do
    case $line in
      closed) closed=yes; continue ;;
      # Ссылка в никуда, папка или устройство — не журнал.
      regular*"$tab"*) ;;
      *) continue ;;
    esac
    path=${line#*"$tab"*"$tab"*"$tab"}
    facts=${line%"$tab$path"}
    if [ -r "$path" ]; then readable=yes; else readable=no; fi
    printf 'file\t%s\t%s\t%s%s\n' "${facts#*"$tab"}" "$readable" "$root" "${path#"$root/."}"
  done
  [ -z "$closed" ] || echo closed
} | sort -t "$tab" -k1,1 -k3,3nr | awk -v limit="$limit" -v FS='\t' '
  $1 != "file" { print; next }
  ++count <= limit { print; next }
  count == limit + 1 { print "more" }'
