# Сценарии скриптов раздела «Порты и соединения»: socket_list.sh и
# socket_owners.sh. Запускаются в одноразовом контейнере от root через
# scripts/test-access.sh; сети, ss и netstat (в Debian) в нём нет. Проверяемые
# скрипты идут от пользователя `u`, где не сказано другое.
failed=0
export LC_ALL=C
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s: %s\n' "$1" "$2"; failed=1; }
# expect NAME WANTED ACTUAL: сравнить ожидаемое с полученным
expect() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "wanted [$2], got [$3]"; fi; }
# look [root]: прочитать порты и программы одним запуском, как приложение;
# ответ в /tmp/out
look() {
  cat /scripts/socket_list.sh /scripts/socket_owners.sh > /tmp/run.sh
  if [ "$1" = root ]; then sh -s -- MM < /tmp/run.sh > /tmp/out 2>/tmp/err
  else su u -s /bin/sh -c 'SSH_CONNECTION="10.0.0.1 5 10.0.0.2 2222" sh -s -- MM < /tmp/run.sh' > /tmp/out 2>/tmp/err; fi
  echo $?
}
# section NAME: часть ответа без метки
section() { awk -v name="MM $1" '/^MM / { on = ($0 == name); next } on' /tmp/out; }
# waiting PORT: протокол, семейство, адрес и uid тех, кто ждёт на порту
waiting() { section listeners | awk -v port="$(printf %04X "$1")" '$4 == port { print $1, $2, $3, $5 }' | sort | paste -s -d ';' -; }
# socket PORT: номер сокета, который ждёт на порту
socket() { section listeners | awk -v port="$(printf %04X "$1")" '$4 == port { print $6; exit }'; }
# owner PORT: имена программ порта
owner() { section owners | awk -F '\t' -v ino="$(socket "$1")" '$1 == ino { print $4 }' | sort | paste -s -d ';' -; }
# totals WHOSE...: итог соединений порта или исходящих
totals() { section totals | awk -v whose="$*" '($1 " " $2 " " $3 " " $4) == whose { print $5, $6, $7, $8 }'; }
# until_open PORT: дождаться, пока порт откроют
until_open() { tries=0; while [ -z "$(look >/dev/null; waiting "$1")" ] && [ $tries -lt 20 ]; do sleep 0.5; tries=$((tries + 1)); done; }

if command -v useradd >/dev/null 2>&1; then useradd -m u; else adduser -D u; fi
uid=$(id -u u)
six=no
if [ -r /proc/net/if_inet6 ] && grep -q '^00000000000000000000000000000001' /proc/net/if_inet6; then six=yes; fi

if command -v perl >/dev/null 2>&1; then
  # Порты 5001 (только сервер), 5002 (все адреса, четыре процесса), 5003 (все
  # адреса IPv6 и IPv4), 5005/udp; к 5001 и 5003 есть соединения. Порт 5005
  # открывается последним: дождаться его — дождаться всех соединений.
  cat > /tmp/serve.pl <<'PERL'
use Socket qw(:all);
$SIG{CHLD} = 'IGNORE';
sub wait4 { my ($address, $port) = @_; socket(my $s, PF_INET, SOCK_STREAM, 0); setsockopt($s, SOL_SOCKET, SO_REUSEADDR, 1); bind($s, sockaddr_in($port, inet_aton($address))) or die; listen($s, 4096); $s }
my $local = wait4("127.0.0.1", 5001); my $all = wait4("0.0.0.0", 5002);
socket(my $udp, PF_INET, SOCK_DGRAM, 0);
my $six;
if ($ARGV[0] eq "yes") { socket($six, PF_INET6, SOCK_STREAM, 0); bind($six, pack_sockaddr_in6(5003, IN6ADDR_ANY)) or die; listen($six, 5) }
my @keep;
sub join4 { my ($to, $from, $port) = @_; socket(my $c, PF_INET, SOCK_STREAM, 0); bind($c, sockaddr_in(0, inet_aton($from))); connect($c, sockaddr_in($port, inet_aton("127.0.0.1"))) or die "$!"; accept(my $a, $to); push @keep, $c, $a }
for my $n (1 .. 3000) { join4($local, "127.0.1." . ($n % 250 + 1), 5001) }
join4($six, "127.0.0.9", 5003) if $six;
$0 = 'my "odd) app';
for (1 .. 3) { if (!fork) { $0 = "worker"; sleep 300; exit } }
bind($udp, sockaddr_in(5005, INADDR_ANY)) or die;
sleep 300;
PERL
  ulimit -n 20000; perl /tmp/serve.pl "$six" & until_open 5005
  odd='my "odd) app;worker;worker;worker'
  su u -s /bin/sh -c "perl -MSocket -e 'socket(S,PF_INET,SOCK_STREAM,0); bind(S,sockaddr_in(6001,INADDR_LOOPBACK)) or die; listen(S,5); sleep 300'" & until_open 6001
  own=perl
else
  # Имя файла — имя процесса: в нём пробел, кавычка и скобка.
  cp /bin/busybox '/tmp/busybox "o) b'; odd='busybox "o) b'
  '/tmp/busybox "o) b' nc -lk -s 127.0.0.1 -p 5001 -e cat & '/tmp/busybox "o) b' nc -lk -s 0.0.0.0 -p 5002 -e cat &
  '/tmp/busybox "o) b' nc -lk -u -s 0.0.0.0 -p 5005 -e cat &
  if [ $six = yes ]; then '/tmp/busybox "o) b' nc -lk -s :: -p 5003 -e cat & fi
  su u -s /bin/sh -c 'nc -lk -s 127.0.0.1 -p 6001 -e cat' & until_open 6001; until_open 5005
  (sleep 300 | nc 127.0.0.1 5001) & (sleep 300 | nc 127.0.0.1 5001) & if [ $six = yes ]; then (sleep 300 | nc 127.0.0.1 5003) & fi
  sleep 1; own=nc
fi

echo "1. ports read by an ordinary user"
expect "exit status" 0 "$(look)"
expect "no complaints" "" "$(cat /tmp/err)"
expect "the byte order" little "$(section order)"
expect "a port of the server itself" "tcp 4 0100007F 0" "$(waiting 5001)"
expect "a port on all addresses" "tcp 4 00000000 0" "$(waiting 5002)"
expect "a UDP port" "udp 4 00000000 0" "$(waiting 5005)"
expect "a port of the user" "tcp 4 0100007F $uid" "$(waiting 6001)"
expect "the owners are named" "0 root;$uid u" "$(section users | sort -n | paste -s -d ';' -)"
expect "the connection of the app" "10.0.0.1 5 10.0.0.2 2222" "$(section connection)"
expect "services are not guessed without ss" "" "$(command -v ss >/dev/null || grep '^MM units' /tmp/out)"

echo "2. connections are folded"
if [ $own = perl ]; then
  expect "all are counted" "3000 0 0 250" "$(totals tcp 4 0100007F 1389)"
  expect "a part of the addresses is listed" 200 "$(section peers | grep -c '^tcp 4 0100007F 1389 ')"
  expect "each with its states" "12 01=12" "$(section peers | awk '$5 == "0201007F" && $4 == "1389" { print $7, $8 }')"
else
  expect "all are counted" "2 0 0 1" "$(totals tcp 4 0100007F 1389)"
  expect "with their states" "0100007F - 2 01=2" "$(section peers | awk '$4 == "1389" { print $5, $6, $7, $8 }')"
fi
expect "the other end is outgoing" yes "$(section peers | grep -q '^tcp out - - 0100007F 1389 ' && echo yes)"
expect "outgoing ones are counted as well" yes "$([ "$(totals all out - - | cut -d ' ' -f 1)" -ge 2 ] && echo yes)"
expect "a port without connections has none" "" "$(totals tcp 4 00000000 138A)"

echo "3. programs"
expect "an own program" $own "$(owner 6001)"
expect "a foreign one is not seen" "" "$(owner 5002)"
expect "root sees it" 0 "$(look root)"
expect "the name comes whole and every process is there" "$odd" "$(owner 5002)"
expect "the group of the process is told" yes "$(section owners | awk -F '\t' '$3 !~ /^\// { bad = 1 } END { print bad ? "no" : "yes" }')"

echo "4. IPv6"
if [ $six = yes ]; then
  look > /dev/null
  expect "a port on all addresses" "tcp 6 00000000000000000000000000000000 0" "$(waiting 5003)"
  expect "a client over IPv4 belongs to it under its own address" yes "$(section peers | grep -q '^tcp 6 00000000000000000000000000000000 138B 0[19]00007F ' && echo yes)"
else
  echo "  SKIPPED: this container has no IPv6"
fi

echo "5. services and containers"
# Ответ ss снят в Debian 12: служба и сокет, который systemd держит за службу.
cat > /usr/local/bin/ss <<'SS'
#!/bin/sh
cat <<'LINES'
tcp LISTEN 0      128    0.0.0.0:22 0.0.0.0:* ino:101 sk:3030 cgroup:/system.slice/ssh.service <-> cgroup:/system.slice/ssh.service
tcp LISTEN 0      4096         *:7777       *:* users:(("systemd",pid=1,fd=35)) uid:7 ino:102 sk:7e31 cgroup:/system.slice/late.socket v6only:0 <-> cgroup:/system.slice/late.socket
tcp LISTEN 0      5      0.0.0.0:9 0.0.0.0:* ino:103 sk:9
LINES
SS
chmod 755 /usr/local/bin/ss; look > /dev/null
expect "the group and v6only of every socket" "101 /system.slice/ssh.service -;102 /system.slice/late.socket 0;103 - -" "$(section units | paste -s -d ';' -)"
printf '#!/bin/sh\necho "ss: unrecognized option --cgroup" >&2\nexit 255\n' > /usr/local/bin/ss
expect "an old ss does not break the list" "0 tcp 4 00000000 0" "$(look) $(waiting 5002)"
expect "and says nothing" "" "$(cat /tmp/err; grep '^MM units' /tmp/out)"
rm /usr/local/bin/ss
printf '#!/bin/sh\nsleep 60\n' > /usr/local/bin/docker-proxy; chmod 755 /usr/local/bin/docker-proxy
/usr/local/bin/docker-proxy -proto tcp -host-ip 0.0.0.0 -host-port 8080 -container-ip 172.18.0.2 -container-port 80 &
sleep 1; look > /dev/null
expect "the port of a container is told" yes "$(section proxies | grep -q -- '-host-port 8080 -container-ip 172.18.0.2 -container-port 80' && echo yes)"

cat > /tmp/fake-proxy <<'PROXY'
#!/bin/sh
sleep 60
PROXY
mkdir -p /tmp/fake; cp /tmp/fake-proxy /tmp/fake/docker-proxy; chmod 755 /tmp/fake /tmp/fake/docker-proxy
su u -s /bin/sh -c '/tmp/fake/docker-proxy -proto tcp -host-ip 0.0.0.0 -host-port 22 -container-ip 172.18.0.2 -container-port 80' &
sleep 1; look > /dev/null
expect "a process that only calls itself docker-proxy is running" 2 "$(grep -lx docker-proxy /proc/[0-9]*/comm | wc -l | tr -d ' ')"
expect "and is not taken for Docker" "" "$(section proxies | grep -e '-host-port 22 ')"

echo "6. what could not be read is a failure"
for tool in awk sort; do
  mkdir -p "/tmp/no-$tool"; printf '#!/bin/sh\necho "%s: out of memory" >&2\nexit 2\n' $tool > "/tmp/no-$tool/$tool"; chmod -R 755 "/tmp/no-$tool"
  PATH="/tmp/no-$tool:$PATH" sh -s -- MM < /tmp/run.sh > /tmp/out 2>/tmp/err; expect "without $tool" 1 $?
  expect "and the reason is told" yes "$(grep -q 'could not be read' /tmp/err && echo yes)"
done

echo "7. a closed port"
look > /dev/null
kill $(section owners | awk -F '\t' -v ino="$(socket 6001)" '$1 == ino { print $2 }'); sleep 1; look > /dev/null
expect "disappears" "" "$(waiting 6001)"

exit $failed
