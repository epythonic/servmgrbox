# Удалённые файлы, место которых ещё занято: их держат открытыми процессы.
# Дописывается к disk_measure.sh и берёт оттуда `mark` и `part`. Ничего не меняет.
# Чужие процессы видит только root.
#
# Части:
#
#   held      устройство числом, inode, занято блоков по 512 байт, номер процесса,
#             прежний путь — от больших к меньшим, не больше двухсот
#   names     номер процесса и его имя
#   devices   устройство как «старший:младший», вид и место подключения, в записи
#             mountinfo
#   end
#
# Файл, открытый несколькими процессами, встречается несколько раз.

# Файл на молчащем сетевом диске остановил бы stat, поэтому у него есть срок.
patient=
if timeout -s KILL 1 true 2>/dev/null; then patient='timeout -s KILL 20'; fi

part held
# shellcheck disable=SC2086
held=$(
  $patient find /proc/[0-9]*/fd -type l 2>/dev/null | tr '\n' '\0' |
    $patient xargs -0 stat -L -c '%h %b %d %i %n %F' 2>/dev/null |
    awk '$1 == 0 && $2 > 0 && $6 == "regular" { print $2, $3, $4, $5 }' | sort -rn | head -n 200
)
printf '%s\n' "$held" | while read -r blocks device inode link; do
  [ -n "$link" ] || continue
  pid=${link#/proc/}; pid=${pid%%/*}
  # Ядро дописывает к пути « (deleted)».
  path=$(readlink "$link" 2>/dev/null | tr '\n\t' '??')
  path=${path%\?}
  [ -n "$path" ] || continue
  printf '%s\t%s\t%s\t%s\t%s\n' "$device" "$inode" "$blocks" "$pid" "${path% (deleted)}"
done
part names
printf '%s\n' "$held" | awk '{ split($4, link, "/"); if (link[3] != "" && !seen[link[3]]++) print link[3] }' |
  while read -r pid; do
    # Имя в status ядро пишет одной строкой.
    printf '%s\t%s\n' "$pid" "$(sed -n 's/^Name:	//p' "/proc/$pid/status" 2>/dev/null)"
  done
part devices
awk '{ for (i = 7; i < NF; i++) if ($i == "-") break; print $3 "\t" $(i+1) "\t" $5 }' /proc/self/mountinfo 2>/dev/null
part end
