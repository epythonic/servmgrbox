# Программы, которые держат открытые порты. Ничего не меняет. От root видны все,
# от обычного пользователя — только его собственные. Рассчитан на POSIX sh,
# BusyBox и GNU.
#
#   MARK    метка строк, делящих вывод на части (script_output.rs)
#
# Часть owners: номер сокета, PID, группа процессов и имя программы через
# табуляцию. Имя последним: в нём бывает что угодно. Порт, программа которого не
# видна, в выводе отсутствует. Часть end — ответ дошёл целиком.
#
# Код выхода 0.
mark=$1

# group PID: группа процесса; в прежней иерархии — та, которую ведёт systemd
group() {
  found=-
  while IFS= read -r line; do
    case $line in
      0::*) found=${line#0::} ;;
      *:name=systemd:*) found=${line#*:name=systemd:}; break ;;
    esac
  done
  printf '%s' "$found"
}

waiting=$(cat /proc/net/tcp /proc/net/tcp6 2>/dev/null | awk '$4 == "0A" { print $10 }'
  cat /proc/net/udp /proc/net/udp6 2>/dev/null | awk '$4 == "07" { print $10 }')

printf '%s owners\n' "$mark"
# Один ls на все процессы: у загруженного сервера открыты десятки тысяч файлов.
ls -ln /proc/[0-9]*/fd 2>/dev/null | WAITING=$waiting awk '
  BEGIN { split(ENVIRON["WAITING"], list, /[ \n]+/); for (i in list) wanted[list[i]] = 1 }
  /^\/proc\/[0-9]+\/fd:$/ { split($0, path, "/"); pid = path[3]; next }
  $NF ~ /^socket:\[/ {
    ino = substr($NF, 9, length($NF) - 9)
    if (ino in wanted && !((ino, pid) in met)) { met[ino, pid] = 1; print ino, pid }
  }
' | while read -r ino pid; do
  # Процесс мог закончиться, пока его искали.
  IFS= read -r name 2>/dev/null < "/proc/$pid/comm" || continue
  printf '%s\t%s\t%s\t%s\n' "$ino" "$pid" "$(group 2>/dev/null < "/proc/$pid/cgroup")" "$name"
done
printf '%s end\n' "$mark"
exit 0
