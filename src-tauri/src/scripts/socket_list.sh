# Открытые порты сервера и соединения, сложенные по адресам. Ничего не меняет,
# root не нужен, программы вроде ss — тоже: всё берётся из /proc/net. Приложение
# отправляет его вместе с socket_owners.sh. Рассчитан на POSIX sh, BusyBox и GNU.
#
#   MARK    метка строк, делящих вывод на части (script_output.rs)
#
# Адреса и порты — шестнадцатеричные, как в ядре. Семейство: 4 или 6.
# Части:
#
#   order      «little» или «big»: порядок байт в адресах
#   listeners  протокол, семейство, адрес, порт, uid, номер сокета
#   totals     чьи соединения (см. ниже), действующие, открывающиеся,
#              закрывающиеся, число разных удалённых адресов
#   peers      чьи, удалённый адрес, удалённый порт или «-», всего, состояния
#              вида «01=5,06=2»; самые частые первыми, не больше предела
#   users      uid и имя
#   units      номер сокета, группа процессов, v6only (0, 1 или «-»). Есть,
#              только если ss умеет их называть
#   proxies    командные строки docker-proxy
#   connection переменная SSH_CONNECTION
#   user       uid того, кто читает: root видит все программы сам
#
# «Чьи» — четыре слова: протокол, семейство, адрес и порт того, кто ждёт
# соединений, а у исходящих — «протокол out - -» (в totals — «all out - -»).
#
# Код выхода 0; 1 — ядро не показывает соединения или разобрать их не удалось.
mark=$1
PATH=$PATH:/usr/sbin:/sbin
part() { printf '%s %s\n' "$mark" "$1"; }

# Сколько удалённых адресов называть у порта и сколько среди исходящих.
port_peers=200
outgoing_peers=500

files=
for name in tcp tcp6 udp udp6; do
  # Без IPv6 файлов tcp6 и udp6 нет.
  if [ -r "/proc/net/$name" ]; then files="$files /proc/net/$name"; fi
done
if [ -z "$files" ]; then echo "/proc/net/tcp is not readable" >&2; exit 1; fi

# Дальше скрипт продолжается чужими командами, поэтому сбой останавливает его сам:
# иначе «не прочитано» выглядело бы как «открытых портов нет».
failed() { echo "the connections could not be read" >&2; exit 1; }

part order
case $(printf '\001\000\000\000' | od -An -tu4 2>/dev/null) in
  *16777216*) echo big ;;
  *) echo little ;;
esac

# Файлы читаются дважды: сперва порты, которые ждут, потом соединения. Их бывают
# сотни тысяч, поэтому складывает их сервер. Строки «P» и «T» разбираются ниже.
folded=$(awk '
  FNR == 1 {
    name = FILENAME
    sub(/.*\//, "", name)
    family = name ~ /6$/ ? 6 : 4
    protocol = substr(name, 1, 3)
    pass = (FILENAME in seen) ? 2 : 1
    seen[FILENAME] = 1
    next
  }
  {
    split($2, here, ":")
    split($3, there, ":")
    waits = protocol == "tcp" ? $4 == "0A" : ($4 == "07" && there[2] == "0000")
  }
  pass == 1 {
    if (waits) {
      print "L", protocol, family, here[1], here[2], $8, $10
      open[protocol " " family " " here[1] " " here[2]] = 1
    }
    next
  }
  waits { next }
  # Клиент IPv4 на сокете IPv6: тот же узел, что и на сокете IPv4.
  substr(there[1], 1, 24) ~ /^0000000000000000(FFFF0000|0000FFFF)$/ { there[1] = substr(there[1], 25) }
  {
    whose = protocol " " family " " here[1] " " here[2]
    port = "-"
    if (!(whose in open)) {
      any = here[1]
      gsub(/./, "0", any)
      whose = protocol " " family " " any " " here[2]
    }
    if (!(whose in open)) {
      # Закрытый сокет UDP без собеседника соединением не считается.
      if (there[2] == "0000") next
      whose = protocol " out - -"
      port = there[2]
    }
    peer = whose " " there[1] " " port
    count[peer SUBSEP $4]++
    total[peer]++
    # Узел, к которому подключены и по TCP, и по UDP, — один узел.
    if (port != "-") whose = "all out - -"
    if (!((whose, there[1]) in met)) { met[whose, there[1]] = 1; addresses[whose]++ }
    kind = $4 == "01" ? 1 : ($4 == "02" || $4 == "03" || $4 == "0C") ? 2 : 3
    sum[whose, kind]++
  }
  END {
    for (key in count) {
      split(key, piece, SUBSEP)
      states[piece[1]] = states[piece[1]] (piece[1] in states && states[piece[1]] != "" ? "," : "") piece[2] "=" count[key]
    }
    for (peer in total) print "P", peer, total[peer], states[peer]
    for (whose in addresses) print "T", whose, sum[whose, 1] + 0, sum[whose, 2] + 0, sum[whose, 3] + 0, addresses[whose]
  }
' $files $files) || failed
peers=$(printf '%s\n' "$folded" | sed -n 's/^P //p' | sort -k7,7nr -k5,5 -k6,6) || failed

part listeners
printf '%s\n' "$folded" | sed -n 's/^L //p'
part totals
printf '%s\n' "$folded" | sed -n 's/^T //p'
part peers
printf '%s\n' "$peers" |
  awk -v port="$port_peers" -v out="$outgoing_peers" '
    NF == 0 { next }
    { limit = $2 == "out" ? out : port }
    shown[$1 " " $2 " " $3 " " $4]++ < limit
  '

part users
# Имена могут жить не в /etc/passwd, а в каталоге организации.
ids=$(printf '%s\n' "$folded" | sed -n 's/^L //p' | awk '!met[$5]++ { print $5 }')
# Без номеров getent перечислил бы всех.
if [ -z "$ids" ]; then :
elif command -v getent >/dev/null 2>&1; then getent passwd $ids
else
  IDS=$ids awk -F : 'BEGIN { split(ENVIRON["IDS"], list, /[ \n]+/); for (i in list) wanted[list[i]] = 1 } $3 in wanted' /etc/passwd
fi 2>/dev/null | awk -F : '{ print $3, $1 }'

# Старый ss не знает --cgroup и отвечает ошибкой: тогда части нет.
if units=$(ss -H -O -tulne --cgroup 2>/dev/null); then
  part units
  printf '%s\n' "$units" | awk '
    {
      ino = group = ""; only = "-"
      for (i = 1; i <= NF; i++) {
        if ($i ~ /^ino:/) ino = substr($i, 5)
        else if (group == "" && $i ~ /^cgroup:/) group = substr($i, 8)
        else if ($i ~ /^v6only:/) only = substr($i, 8)
      }
      if (ino != "") print ino, (group == "" ? "-" : group), only
    }'
fi

part proxies
for file in $(grep -lx docker-proxy /proc/[0-9]*/comm 2>/dev/null); do
  # Назваться так может любой процесс, а настоящий Docker запускает от root.
  # Владелец файлов в /proc не годится: процесс может его скрыть.
  grep -q '^Uid:[[:space:]]*0[[:space:]]' "${file%comm}status" 2>/dev/null || continue
  tr '\0' ' ' < "${file%comm}cmdline" 2>/dev/null && echo
done

part connection
printf '%s\n' "$SSH_CONNECTION"

part user
id -u
