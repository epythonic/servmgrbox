# На каких адресах сервер слушает порт TCP. Ничего не меняет, root не нужен.
# Рассчитан на POSIX sh, BusyBox и GNU.
#
#   MARK    метка строк, делящих вывод на части (script_output.rs)
#   PORT    номер порта, десятичный
#
# Части:
#
#   order      «little» или «big»: порядок байт в адресах
#   listening  адрес в виде ядра и номер сокета
#
# Код выхода 0; 1 — ядро не показывает соединения.
mark=$1
port=$(printf '%04X' "$2")

if [ ! -r /proc/net/tcp ]; then echo "/proc/net/tcp is not readable" >&2; exit 1; fi

printf '%s order\n' "$mark"
case $(printf '\001\000\000\000' | od -An -tu4 2>/dev/null) in
  *16777216*) echo big ;;
  *) echo little ;;
esac

printf '%s listening\n' "$mark"
# Без IPv6 файла tcp6 нет.
for file in /proc/net/tcp /proc/net/tcp6; do
  if [ -r "$file" ]; then cat "$file"; fi
done | awk -v port="$port" '$4 == "0A" { split($2, here, ":"); if (here[2] == port) print here[1], $10 }'
