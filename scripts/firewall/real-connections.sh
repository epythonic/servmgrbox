#!/usr/bin/env bash
# Проверяет настоящими соединениями, что правила действуют так, как о них
# говорит приложение. Команды здесь те же, что строит
# src-tauri/src/firewall/change.rs: разрешение одной записью, запрет в UFW
# через `prepend`, запрет в firewalld через rich rule, удаление по тексту.
#
#   scripts/firewall/real-connections.sh UFW_IMAGE FIREWALLD_IMAGE
#
# Запускается из scripts/test-firewall.sh. Создаёт закрытую сеть Docker без
# выхода наружу и в ней сервер с UFW, сервер с firewalld и два клиента с
# разными адресами: по второму видно, что запрет для адреса касается только
# его. Всё созданное удаляется при выходе. Серверу с firewalld нужен systemd;
# если такой контейнер не запускается, его часть пропускается со словом
# SKIPPED.
#
# Отдельно проверяется, почему приложение подтверждает изменение двумя
# соединениями (verify в src-tauri/src/firewall/enable.rs): соединение, которое
# закрылось при выключенном файрволе, ядро помнит открытым, и новое с того же
# порта проходит мимо правил.
set -uo pipefail

ufw_image="$1"
firewalld_image="$2"
tag="sbx-fwtest-$$"
net="$tag-net"
failed=0

# cleanup: удалить только то, что создал этот прогон
cleanup() {
  docker rm -f "$tag-ufw" "$tag-fwd" "$tag-a" "$tag-b" >/dev/null 2>&1
  docker network rm "$net" >/dev/null 2>&1
}
trap cleanup EXIT

# ip_of CONTAINER: адрес контейнера в закрытой сети
ip_of() { docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' "$1"; }
# run COMMAND...: выполнить команду настройки; её отказ — провал набора
run() {
  if ! "$@" >/dev/null 2>&1; then
    echo "  FAIL  the command was refused: $*"
    failed=1
  fi
}
# expect NAME CLIENT ADDRESS PORT open|closed: соединиться с порта клиента.
# Закрытый порт — и отказ, и молчание до истечения двух секунд.
expect() {
  local got=closed
  if docker exec "$tag-$2" nc -z -w 2 "$3" "$4" >/dev/null 2>&1; then got=open; fi
  if [ "$got" = "$5" ]; then
    echo "  ok    $1"
  else
    echo "  FAIL  $1: port $4 is $got for client $2, wanted $5"
    failed=1
  fi
}

# hold ADDRESS PORT FROM: открыть с порта FROM соединение и держать его до release
hold() {
  docker exec "$tag-a" sh -c \
    "rm -f /tmp/release; until [ -e /tmp/release ]; do sleep 0.2; done | nc -p $3 $1 $2" >/dev/null 2>&1 &
  held=$!
  for _ in $(seq 1 50); do
    if docker exec "$tag-a" netstat -tn | grep -q ":$3 .*ESTABLISHED"; then return; fi
    sleep 0.2
  done
  echo "  FAIL  the connection from port $3 did not open"
  failed=1
}
# release: закрыть это соединение и дождаться его конца
release() {
  run docker exec "$tag-a" touch /tmp/release
  wait "$held"
}
# expect_from NAME ADDRESS PORT FROM open|closed: соединиться с порта FROM
expect_from() {
  local got=closed
  if docker exec "$tag-a" nc -z -w 2 -p "$4" "$2" "$3" >/dev/null 2>&1; then got=open; fi
  if [ "$got" = "$5" ]; then
    echo "  ok    $1"
  else
    echo "  FAIL  $1: port $3 is $got from port $4, wanted $5"
    failed=1
  fi
}
# forgotten ADDRESS PORT: порт уже закрыт правилами, а соединение с порта 50001
# закрылось, пока файрвол был выключен
forgotten() {
  expect_from "a new connection does not pass a closed port" "$1" "$2" 50002 closed
  expect_from "but passes from the port of a connection the kernel still remembers" "$1" "$2" 50001 open
  expect_from "and only once" "$1" "$2" 50001 closed
}
# untrack CONTAINER COMMAND: убрать таблицу NAT, которую Docker держит в
# контейнере для своего DNS: из-за неё ядро следит за соединениями и без файрвола
untrack() { run docker exec "$tag-$1" sh -c "$2"; }

if ! docker network create --internal "$net" >/dev/null; then
  echo "  FAIL  the closed network could not be created"
  exit 1
fi
for client in a b; do
  run docker run -d --name "$tag-$client" --network "$net" "$ufw_image" sleep 600
done
a="$(ip_of "$tag-a")"

echo
echo "== real connections to a server with UFW"
run docker run -d --name "$tag-ufw" --network "$net" --cap-add NET_ADMIN "$ufw_image" sleep 600
u="$(ip_of "$tag-ufw")"
for port in 6060 7070 8080 9090; do
  docker exec -d "$tag-ufw" nc -lk -p "$port" -e /bin/true
done
# ufw WORD...: команда ufw на сервере
ufw() { run docker exec "$tag-ufw" ufw "$@"; }

expect "everything is open while UFW is off" a "$u" 8080 open
ufw --force enable
expect "a port without a rule is closed" a "$u" 8080 closed
ufw allow 8080/tcp
expect "an allow opens the port" a "$u" 8080 open
ufw prepend deny from "$a" to any port 8080 proto tcp
expect "a deny for an address closes the port under an allow for everyone" a "$u" 8080 closed
expect "and leaves it open for another address" b "$u" 8080 open
ufw delete deny from "$a" to any port 8080 proto tcp
expect "removing the deny opens the port again" a "$u" 8080 open
ufw delete allow 8080/tcp
expect "removing the allow closes the port" a "$u" 8080 closed

ufw allow 9090
expect "an allow written in the terminal for both protocols opens the port" a "$u" 9090 open
ufw prepend deny 9090/tcp
expect "a deny put first closes a port that a wider allow opens" a "$u" 9090 closed

ufw allow 7070/tcp
expect "a port is open before the deny replaces its allow" a "$u" 7070 open
ufw delete allow 7070/tcp
ufw prepend deny 7070/tcp
expect "a deny in place of the same allow closes the port" a "$u" 7070 closed

ufw allow from "$a" to any port 6060 proto tcp
expect "an allow for an address opens the port for it" a "$u" 6060 open
expect "and for nobody else" b "$u" 6060 closed

untrack ufw 'iptables -t nat -F; iptables -t nat -X'
docker exec -d "$tag-ufw" nc -lk -p 5050 -e /bin/cat
ufw allow 5050/tcp
hold "$u" 5050 50001
ufw disable
release
ufw --force enable
ufw delete allow 5050/tcp
forgotten "$u" 5050

echo
echo "== real connections to a server with firewalld"
started=no
if docker run -d --name "$tag-fwd" --network "$net" \
  --cap-add SYS_ADMIN --cap-add NET_ADMIN --security-opt writable-cgroups=true --cgroupns=private \
  --tmpfs /run --tmpfs /run/lock --tmpfs /tmp "$firewalld_image" >/dev/null 2>&1; then
  for _ in $(seq 1 30); do
    docker exec "$tag-fwd" systemctl start firewalld >/dev/null 2>&1
    if [ "$(docker exec "$tag-fwd" firewall-cmd --state 2>/dev/null)" = running ]; then
      started=yes
      break
    fi
    sleep 1
  done
fi
if [ "$started" = no ]; then
  echo "  SKIPPED: a container with systemd and firewalld did not start on this Docker"
else
  f="$(ip_of "$tag-fwd")"
  for port in 8080 9090; do
    docker exec -d "$tag-fwd" python3 -m http.server "$port"
  done
  sleep 1
  # fw OPTION: правка зоны в работающих настройках, как её делает приложение
  fw() { run docker exec "$tag-fwd" firewall-cmd --zone=public "$@"; }
  deny_for_a="rule family=\"ipv4\" source address=\"$a\" port port=\"8080\" protocol=\"tcp\" drop"
  deny_ssh='rule port port="22" protocol="tcp" drop'
  allow_for_a="rule family=\"ipv4\" source address=\"$a\" port port=\"9090\" protocol=\"tcp\" accept"

  expect "the port of the ssh service is open" a "$f" 22 open
  expect "a port without a rule is closed" a "$f" 8080 closed
  fw --add-port=8080/tcp
  expect "an allow opens the port" a "$f" 8080 open
  fw --add-rich-rule="$deny_for_a"
  expect "a deny for an address closes the port under an allow for everyone" a "$f" 8080 closed
  expect "and leaves it open for another address" b "$f" 8080 open
  fw --remove-rich-rule="$deny_for_a"
  expect "removing the deny opens the port again" a "$f" 8080 open
  fw --add-rich-rule="$deny_ssh"
  expect "a deny closes a port that a service opens" a "$f" 22 closed
  fw --remove-rich-rule="$deny_ssh"
  expect "removing it opens the port of the service again" a "$f" 22 open
  fw --remove-port=8080/tcp
  expect "removing the allow closes the port" a "$f" 8080 closed
  fw --add-rich-rule="$allow_for_a"
  expect "an allow for an address opens the port for it" a "$f" 9090 open
  expect "and for nobody else" b "$f" 9090 closed

  untrack fwd 'nft delete table ip nat'
  fw --add-port=8080/tcp
  hold "$f" 8080 50001
  run docker exec "$tag-fwd" systemctl stop firewalld
  release
  # После перезапуска действуют постоянные настройки: порта 8080 в них нет.
  run docker exec "$tag-fwd" systemctl start firewalld
  # systemctl отвечает раньше, чем правила встали на место; firewall-cmd ждёт их.
  run docker exec "$tag-fwd" firewall-cmd --state
  forgotten "$f" 8080
fi

exit "$failed"
