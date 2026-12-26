# Удалённые файлы, место которых ещё занято: их держат открытыми процессы.
# Дописывается к disk_measure.sh и берёт оттуда `mark` и `part`. Ничего не меняет.
# Чужие процессы видит только root.
#
# Части:
#
#   held      устройство числом, inode, занято блоков по 512 байт, сколько
#             процессов держат файл, номер процесса, номер подключения, прежний
#             путь — от больших файлов к меньшим, не больше двухсот файлов и
#             двадцати процессов на файл
#   names     номер процесса и его имя
#   devices   номер подключения, устройство как «старший:младший», вид, папка
#             источника и место подключения, в записи mountinfo
#   end
#
# Файл, открытый несколькими процессами, встречается несколько раз. На btrfs stat
# называет устройство подтома, которого в mountinfo нет: диск там узнаётся по
# номеру подключения из fdinfo. У процесса в контейнере эти номера свои.

# Файл на молчащем сетевом диске остановил бы stat, поэтому у него есть срок.
patient=
if timeout -s KILL 1 true 2>/dev/null; then patient='timeout -s KILL 20'; fi

part held
# shellcheck disable=SC2086
held=$(
  $patient find /proc/[0-9]*/fd -type l 2>/dev/null | tr '\n' '\0' |
    $patient xargs -0 stat -L -c '%h %b %d %i %n %F' 2>/dev/null |
    awk '$1 == 0 && $2 > 0 && $6 == "regular" { print $2, $3, $4, $5 }' | sort -rn |
    awk '
      {
        file = $2 " " $3
        split($4, link, "/")
        if (!(file in size)) { if (files == 200) next; order[++files] = file; size[file] = $1 }
        if (seen[file, link[3]]++) next
        if (++holders[file] <= 20) path[file, holders[file]] = $4
      }
      END {
        for (i = 1; i <= files; i++) {
          file = order[i]
          for (n = 1; n <= holders[file] && n <= 20; n++) print size[file], file, holders[file], path[file, n]
        }
      }'
)
printf '%s\n' "$held" | while read -r blocks device inode holders link; do
  [ -n "$link" ] || continue
  pid=${link#/proc/}; pid=${pid%%/*}
  # Ядро дописывает к пути « (deleted)».
  path=$(readlink "$link" 2>/dev/null | tr '\n\t' '??')
  path=${path%\?}
  [ -n "$path" ] || continue
  mount=$(sed -n 's/^mnt_id:[^0-9]*//p' "/proc/$pid/fdinfo/${link##*/}" 2>/dev/null)
  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$device" "$inode" "$blocks" "$holders" "$pid" "${mount:--}" "${path% (deleted)}"
done
part names
printf '%s\n' "$held" | awk '{ split($5, link, "/"); if (link[3] != "" && !seen[link[3]]++) print link[3] }' |
  while read -r pid; do
    # Имя в status ядро пишет одной строкой.
    printf '%s\t%s\n' "$pid" "$(sed -n 's/^Name:	//p' "/proc/$pid/status" 2>/dev/null)"
  done
part devices
awk '{ for (i = 7; i < NF; i++) if ($i == "-") break; print $1 "\t" $3 "\t" $(i+1) "\t" $4 "\t" $5 }' /proc/self/mountinfo 2>/dev/null
part end
