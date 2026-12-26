# Сценарии tunnel_listens.sh: на каких адресах сервер слушает порт. Идут внутри
# одноразового контейнера; запускает их scripts/test-access.sh.
failed=0
# expect WHAT WANTED GOT: сверяет ответ с ожидаемым
expect() {
  if [ "$2" = "$3" ]; then echo "  ok    $1"; else echo "  FAIL  $1: wanted [$2], got [$3]"; failed=1; fi
}
# listens PORT: адреса порта глазами обычного пользователя, через пробел
listens() {
  su u -s /bin/sh -c "sh -s -- MM $1" < /scripts/tunnel_listens.sh > /tmp/out 2>/tmp/err; code=$?
  awk '/^MM / { on = ($0 == "MM listening"); next } on { print $1 }' /tmp/out | sort | paste -s -d ' ' -
}

if command -v useradd >/dev/null 2>&1; then useradd -m u; else adduser -D u; fi
six=no
if [ -r /proc/net/if_inet6 ] && grep -q '^00000000000000000000000000000001' /proc/net/if_inet6; then six=yes; fi
if command -v perl >/dev/null 2>&1; then
  # wait_on ADDRESS PORT: ждёт соединений на адресе
  wait_on() { perl -MSocket=:all -e 'my ($a, $p) = @ARGV; my $six = $a =~ /:/; socket(my $s, $six ? PF_INET6 : PF_INET, SOCK_STREAM, 0); setsockopt($s, SOL_SOCKET, SO_REUSEADDR, 1); setsockopt($s, IPPROTO_IPV6, IPV6_V6ONLY, 1) if $six; bind($s, $six ? pack_sockaddr_in6($p, inet_pton(AF_INET6, $a)) : sockaddr_in($p, inet_aton($a))) or die $!; listen($s, 5); sleep 60' "$1" "$2" & }
else
  # wait_on ADDRESS PORT: ждёт соединений на адресе
  wait_on() { nc -lk -s "$1" -p "$2" -e cat & }
fi

wait_on 127.0.0.1 5001; wait_on 0.0.0.0 5002; wait_on 127.0.0.1 15001
if [ $six = yes ]; then wait_on ::1 5001; fi
sleep 1

echo "1. addresses of a port"
if [ $six = yes ]; then
  expect "both addresses of the server itself" "00000000000000000000000001000000 0100007F" "$(listens 5001)"
else
  echo "  SKIPPED: this container has no IPv6"
fi
expect "all addresses" "00000000" "$(listens 5002)"
expect "a port nobody waits on" "" "$(listens 5003)"
listens 5002 > /dev/null
expect "exit status" 0 "$code"
expect "no complaints" "" "$(cat /tmp/err)"
expect "the byte order" little "$(sed -n 2p /tmp/out)"
expect "every address has its socket" yes "$(awk '/^MM / { on = ($0 == "MM listening"); next } on && $2 !~ /^[1-9][0-9]*$/ { bad = 1 } END { print bad ? "no" : "yes" }' /tmp/out)"

exit $failed
