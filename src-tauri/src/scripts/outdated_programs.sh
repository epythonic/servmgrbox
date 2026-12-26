# Программы, которые работают с файлами, заменёнными или удалёнными при
# обновлении. Ничего не меняет. От root видны все процессы, от обычного
# пользователя — только его собственные. Рассчитан на POSIX sh, BusyBox и GNU.
#
#   MARK    метка строк, делящих вывод на части (script_output.rs)
#
# Части:
#
#   unread    сколько процессов прочитать не разрешили
#   programs  PID, группа процессов, имя программы и файл через табуляцию, по
#             строке на файл. Имя и файл — чужие слова: табуляции в них заменены
#   end       ответ дошёл до конца
#
# Считаются только исполняемые участки файлов из системных папок: удалённый
# временный файл, разделяемая память и memfd ни о чём не говорят. Процессы
# других пространств PID — это контейнеры: их файлы обновляют не здесь.
#
# FAKE_PROC — папка для сценариев, на сервере это /proc. Код выхода 0.
mark=$1
LC_ALL=C
export LC_ALL
proc=${FAKE_PROC:-/proc}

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

own=$(readlink "$proc/self/ns/pid" 2>/dev/null)
printf '%s unread\n' "$mark"
# Отказ приходит при чтении, а не при открытии, поэтому читается первая строка.
grep -m 1 -l . "$proc"/[0-9]*/maps 2>&1 >/dev/null | grep -c 'Permission denied'
printf '%s programs\n' "$mark"
grep -Hs ' (deleted)$' "$proc"/[0-9]*/maps | awk '
  {
    # «/proc/PID/maps:адреса права смещение устройство inode путь (deleted)»
    split($1, head, ":")
    count = split(head[1], path, "/")
    pid = path[count - 1]
    if ($2 !~ /x/) next
    # Путь — всё после номера inode: пробелы в нём бывают.
    rest = $0
    for (i = 1; i <= 5; i++) sub(/^[^ ]+ +/, "", rest)
    sub(/ \(deleted\)$/, "", rest)
    if (rest !~ /^\/(usr|lib|lib32|lib64|libx32|bin|sbin|opt)\//) next
    gsub(/\t/, " ", rest)
    if (!((pid, rest) in met)) { met[pid, rest] = 1; printf "%s\t%s\n", pid, rest }
  }
' | while IFS='	' read -r pid file; do
  # Процесс мог закончиться, пока его искали.
  IFS= read -r name 2>/dev/null < "$proc/$pid/comm" || continue
  space=$(readlink "$proc/$pid/ns/pid" 2>/dev/null)
  if [ -n "$own" ] && [ -n "$space" ] && [ "$space" != "$own" ]; then continue; fi
  printf '%s\t%s\t%s\t%s\n' "$pid" "$(group 2>/dev/null < "$proc/$pid/cgroup")" "$(printf %s "$name" | tr '\t' ' ')" "$file"
done
printf '%s end\n' "$mark"
exit 0
