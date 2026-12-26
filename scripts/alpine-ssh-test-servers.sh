#!/usr/bin/env bash
# Тестовые SSH-серверы в Docker: для живых тестов и для проверки приложения
# вручную, в том числе с несколькими серверами сразу.
#
# Команды:
#   ./scripts/alpine-ssh-test-servers.sh up            # создать все серверы и проверить вход
#   ./scripts/alpine-ssh-test-servers.sh up-firewall   # пересоздать только сервер с файрволом
#   ./scripts/alpine-ssh-test-servers.sh up-systemd    # пересоздать только сервер с systemd
#   ./scripts/alpine-ssh-test-servers.sh up-firewalld  # пересоздать только сервер с firewalld
#   ./scripts/alpine-ssh-test-servers.sh up-logind     # пересоздать только сервер, который можно перезагружать
#   ./scripts/alpine-ssh-test-servers.sh up-docker     # создать сервер с настоящим Docker
#   ./scripts/alpine-ssh-test-servers.sh stop          # остановить, контейнеры остаются
#   ./scripts/alpine-ssh-test-servers.sh start         # запустить остановленные
#   ./scripts/alpine-ssh-test-servers.sh down          # остановить и удалить
#   ./scripts/alpine-ssh-test-servers.sh status        # состояние и порты
#   ./scripts/alpine-ssh-test-servers.sh test          # войти на первые три и выполнить команду
#   ./scripts/alpine-ssh-test-servers.sh logs N        # журнал sshd сервера N (1, 2 или 3)
#   ./scripts/alpine-ssh-test-servers.sh help          # эта справка
#
# Серверы:
#   sbx-alpine-1, -2, -3   порты 2221, 2222, 2223. Alpine с OpenSSH.
#   sbx-alpine-fw          порт 2224. Ещё UFW, sudo и право NET_ADMIN: тесты
#                          включают на нём файрвол, поэтому он отдельный. Пакеты
#                          берёт только из местных репозиториев.
#   sbx-debian-systemd     порт 2225. Debian с systemd, APT и журналом для тестов
#                          служб, пакетов и журналов. Описан в
#                          scripts/debian-systemd/. Нужен Docker, который знает
#                          writable-cgroups (проверено на 29.10); без него
#                          остальные серверы работают.
#   sbx-debian-firewalld   порт 2227. Debian с systemd и firewalld (выключен),
#                          право NET_ADMIN. Описан в scripts/debian-firewalld/.
#                          Есть fwadmin с sudo без пароля и plain без прав.
#                          Требует от Docker того же, что и сервер с systemd.
#   sbx-debian-logind      порт 2228. Debian с systemd, D-Bus и logind: держит срок
#                          перезагрузки и после неё возвращается. Описан в
#                          scripts/debian-logind/. Есть fwadmin с sudo без пароля
#                          и plain без прав. Требует от Docker того же.
#   sbx-docker             порт 2226. Настоящий Docker внутри контейнера, для
#                          тестов раздела «Контейнеры». Ему нужен --privileged,
#                          то есть почти полный доступ к Docker этого
#                          компьютера, поэтому `up` его не создаёт. Контейнеров
#                          разработчика он не видит.
#
# Вход: localhost, пользователь root, пароль servmgrbox123. На первых трёх есть
# ещё cshuser с оболочкой tcsh и тем же паролем. Вручную:
#   ssh -p 2221 root@localhost
#
# Пароль известен всем, поэтому порты открыты только для этого компьютера.
#
# Что стоит знать:
#   - Серверы одноразовые: `up` каждый раз создаёт их заново, и ключи хостов
#     меняются. Если ssh об этом предупреждает:
#     ssh-keygen -R "[localhost]:2221"
#   - Для проверки входа без ввода пароля нужен sshpass.

set -euo pipefail

PASSWORD="servmgrbox123"
IMAGES=("alpine:latest" "alpine:latest" "alpine:latest")
PORTS=(2221 2222 2223)

name() { echo "sbx-alpine-$1"; }

# Настройка контейнера: ставит sshd, задаёт пароль root, разрешает вход по паролю
# и создаёт ключи. Добавляет cshuser с оболочкой tcsh: приложение
# должно работать и там, где оболочка не понимает POSIX sh. busybox-suid даёт
# обычным пользователям `crontab`, как на настоящем сервере.
setup_cmd() {
  cat <<EOF
apk add --no-cache openssh-server tcsh busybox-suid &&
echo 'root:${PASSWORD}' | chpasswd &&
adduser -D -s /bin/tcsh cshuser &&
echo 'cshuser:${PASSWORD}' | chpasswd &&
sed -i 's/^#\?PasswordAuthentication.*/PasswordAuthentication yes/' /etc/ssh/sshd_config &&
sed -i 's/^#\?PermitRootLogin.*/PermitRootLogin yes/' /etc/ssh/sshd_config &&
ssh-keygen -A
EOF
}

# server_cmd SETUP: команда контейнера. Настройка выполняется один раз: после
# `stop` и `start` пользователи и ключи уже есть. sshd становится первым
# процессом.
server_cmd() {
  printf '[ -e /ready ] || { %s\ntouch /ready; } && exec /usr/sbin/sshd -D -e' "$1 &&"
}

up_one() {
  local i="$1"
  docker rm -f "$(name "$i")" >/dev/null 2>&1 || true
  docker run -d --name "$(name "$i")" -p "127.0.0.1:${PORTS[$((i-1))]}:22" \
    "${IMAGES[$((i-1))]}" /bin/sh -c "$(server_cmd "$(setup_cmd)")" >/dev/null
  echo "  [ok] $(name "$i")  →  localhost:${PORTS[$((i-1))]}"
}

# Сервер с файрволом: та же настройка, UFW и право менять свой фильтр пакетов.
FIREWALL_NAME="sbx-alpine-fw"
FIREWALL_PORT=2224

# Кроме UFW здесь есть sudo и три пользователя, чтобы скрипты запускались как на
# настоящем сервере: fwadmin пользуется sudo без пароля, fwpass — с паролем.
# `use_pty` включён, потому что с ним sudo при выходе обрывает фоновые процессы,
# а у fwpass нет запомненного входа (timestamp_timeout=0): скрипт не должен на
# него рассчитывать. fwshell без пароля может запускать только оболочку:
# приложение должно это заметить и пароль не отправлять. Журнал sudo показывает,
# сколько неверных паролей он видел.
#
# У сервера есть сертификат хоста, который не должен выглядеть сменой ключа, и
# пересылка соединений, чтобы проверять его как промежуточный. Наказание за частые
# подключения выключено: тесты ключей подключаются много раз без входа. Часы идут
# по UTC+5:30: так заметен прогноз cron, посчитанный по UTC.
firewall_setup_cmd() {
  cat <<EOF
apk add --no-cache ufw sudo openssh-server tzdata conntrack-tools &&
cp /usr/share/zoneinfo/Asia/Kolkata /etc/localtime &&
adduser -D fwadmin && echo 'fwadmin:${PASSWORD}' | chpasswd &&
adduser -D fwpass && echo 'fwpass:${PASSWORD}' | chpasswd &&
adduser -D fwshell && echo 'fwshell:${PASSWORD}' | chpasswd &&
printf 'Defaults use_pty\\nDefaults logfile=/var/log/sudo.log\\nDefaults:fwpass timestamp_timeout=0\\nfwadmin ALL=(ALL) NOPASSWD: ALL\\nfwpass ALL=(ALL) ALL\\nfwshell ALL=(ALL) ALL\\nfwshell ALL=(ALL) NOPASSWD: /bin/sh\\n' > /etc/sudoers.d/servmgrbox-test &&
chmod 440 /etc/sudoers.d/servmgrbox-test &&
ssh-keygen -A &&
ssh-keygen -q -t ed25519 -N '' -f /etc/ssh/test_ca &&
ssh-keygen -q -s /etc/ssh/test_ca -I test-host -h /etc/ssh/ssh_host_ed25519_key.pub &&
sed -i '/^AllowTcpForwarding/d' /etc/ssh/sshd_config &&
printf 'HostKey /etc/ssh/ssh_host_ed25519_key\nHostKey /etc/ssh/ssh_host_ecdsa_key\nHostKey /etc/ssh/ssh_host_rsa_key\nHostCertificate /etc/ssh/ssh_host_ed25519_key-cert.pub\nAllowTcpForwarding yes\nPerSourcePenalties no\n' >> /etc/ssh/sshd_config
EOF
}

# packages_setup_cmd: местные репозитории apk для тестов раздела «Пакеты».
# Выполняется последней: внешние репозитории после неё отключены.
packages_setup_cmd() { echo "apk add --no-cache abuild && sh /make-apk-repo.sh"; }

up_firewall() {
  docker rm -f "$FIREWALL_NAME" >/dev/null 2>&1 || true
  docker run -d --name "$FIREWALL_NAME" --cap-add NET_ADMIN -p "127.0.0.1:${FIREWALL_PORT}:22" \
    -v "$(cd "$(dirname "$0")" && pwd)/packages/make-apk-repo.sh:/make-apk-repo.sh:ro" \
    alpine:latest /bin/sh -c "$(server_cmd "$(firewall_setup_cmd) && $(setup_cmd) && $(packages_setup_cmd)")" >/dev/null
  echo "  [ok] $FIREWALL_NAME  →  localhost:${FIREWALL_PORT}  (UFW, NET_ADMIN)"
}

# Сервер с systemd. Образ собирается каждый раз, но Docker хранит слои, поэтому
# без изменений в описании это занимает около секунды.
SYSTEMD_NAME="sbx-debian-systemd"
SYSTEMD_PORT=2225
SYSTEMD_IMAGE="servmgrbox-test-systemd"

up_systemd() {
  docker rm -f "$SYSTEMD_NAME" >/dev/null 2>&1 || true
  if docker build -q -t "$SYSTEMD_IMAGE" --build-arg "PASSWORD=${PASSWORD}" \
      -f "$(dirname "$0")/debian-systemd/Dockerfile" "$(dirname "$0")" >/dev/null &&
    docker run -d --name "$SYSTEMD_NAME" -p "127.0.0.1:${SYSTEMD_PORT}:22" \
      --cap-add SYS_ADMIN --security-opt writable-cgroups=true --cgroupns=private \
      --tmpfs /run --tmpfs /run/lock --tmpfs /tmp "$SYSTEMD_IMAGE" >/dev/null; then
    echo "  [ok] $SYSTEMD_NAME  →  localhost:${SYSTEMD_PORT}  (systemd, APT)"
  else
    docker rm -f "$SYSTEMD_NAME" >/dev/null 2>&1 || true
    echo "  [--] $SYSTEMD_NAME did not start; this Docker may not know writable-cgroups." >&2
    echo "       The live tests of services and packages will fail, the others will not." >&2
  fi
}

# Сервер с firewalld. Ему нужен systemd, а правилам — право NET_ADMIN. Пакеты
# ставятся при сборке образа, поэтому первый раз нужна сеть.
FIREWALLD_NAME="sbx-debian-firewalld"
FIREWALLD_PORT=2227
FIREWALLD_IMAGE="servmgrbox-test-firewalld"

up_firewalld() {
  docker rm -f "$FIREWALLD_NAME" >/dev/null 2>&1 || true
  if docker build -q -t "$FIREWALLD_IMAGE" --build-arg "PASSWORD=${PASSWORD}" \
      "$(dirname "$0")/debian-firewalld" >/dev/null &&
    docker run -d --name "$FIREWALLD_NAME" -p "127.0.0.1:${FIREWALLD_PORT}:22" \
      --cap-add SYS_ADMIN --cap-add NET_ADMIN --security-opt writable-cgroups=true --cgroupns=private \
      --tmpfs /run --tmpfs /run/lock --tmpfs /tmp "$FIREWALLD_IMAGE" >/dev/null; then
    echo "  [ok] $FIREWALLD_NAME  →  localhost:${FIREWALLD_PORT}  (systemd, firewalld)"
  else
    docker rm -f "$FIREWALLD_NAME" >/dev/null 2>&1 || true
    echo "  [--] $FIREWALLD_NAME did not start; this Docker may not know writable-cgroups." >&2
    echo "       The live tests of firewalld will be skipped, the others will not." >&2
  fi
}

# Сервер, который перезагружают тесты «Обслуживания». Для systemd в контейнере
# перезагрузка и выключение — конец контейнера, и Docker запускает его снова.
LOGIND_NAME="sbx-debian-logind"
LOGIND_PORT=2228
LOGIND_IMAGE="servmgrbox-test-logind"

up_logind() {
  docker rm -f "$LOGIND_NAME" >/dev/null 2>&1 || true
  if docker build -q -t "$LOGIND_IMAGE" --build-arg "PASSWORD=${PASSWORD}" \
      "$(dirname "$0")/debian-logind" >/dev/null &&
    docker run -d --name "$LOGIND_NAME" --restart always -p "127.0.0.1:${LOGIND_PORT}:22" \
      --cap-add SYS_ADMIN --security-opt writable-cgroups=true --cgroupns=private \
      --tmpfs /run --tmpfs /run/lock --tmpfs /tmp "$LOGIND_IMAGE" >/dev/null; then
    echo "  [ok] $LOGIND_NAME  →  localhost:${LOGIND_PORT}  (systemd, logind, can be rebooted)"
  else
    docker rm -f "$LOGIND_NAME" >/dev/null 2>&1 || true
    echo "  [--] $LOGIND_NAME did not start; this Docker may not know writable-cgroups." >&2
    echo "       The live tests of reboots will be skipped, the others will not." >&2
  fi
}

# Сервер с настоящим Docker. Образ alpine:3 копируется внутрь с этого
# компьютера, чтобы тестам не нужна была сеть. TLS выключен: служба слушает только
# свой сокет.
DOCKER_NAME="sbx-docker"
DOCKER_PORT=2226

up_docker() {
  docker rm -f -v "$DOCKER_NAME" >/dev/null 2>&1 || true
  docker run -d --privileged --name "$DOCKER_NAME" -p "127.0.0.1:${DOCKER_PORT}:22" \
    -e DOCKER_TLS_CERTDIR= --entrypoint /bin/sh docker:dind \
    -c "[ -e /ready ] || { $(setup_cmd) && touch /ready; } || exit 1; rm -f /var/run/docker.pid; dockerd-entrypoint.sh dockerd --host=unix:///var/run/docker.sock >/var/log/dockerd.log 2>&1 & exec /usr/sbin/sshd -D -e" >/dev/null
  local tries=0
  until docker exec "$DOCKER_NAME" sh -c 'docker info && [ -e /ready ]' >/dev/null 2>&1; do
    tries=$((tries + 1))
    if [ "$tries" -ge 60 ]; then
      echo "  [--] $DOCKER_NAME did not start:" >&2
      docker exec "$DOCKER_NAME" tail -5 /var/log/dockerd.log >&2 || docker logs --tail 5 "$DOCKER_NAME" >&2
      return 1
    fi
    sleep 1
  done
  docker image inspect alpine:3 >/dev/null 2>&1 || docker pull -q alpine:3 >/dev/null
  docker save alpine:3 | docker exec -i "$DOCKER_NAME" docker load >/dev/null
  echo "  [ok] $DOCKER_NAME  →  localhost:${DOCKER_PORT}  (Docker, --privileged)"
}

cmd_up() {
  command -v docker >/dev/null || { echo "ERROR: docker not found" >&2; exit 1; }
  docker info >/dev/null 2>&1 || { echo "ERROR: docker daemon not running" >&2; exit 1; }

  echo "Creating 3 Alpine SSH servers..."
  for i in 1 2 3; do up_one "$i"; done
  up_firewall
  up_systemd
  up_firewalld
  up_logind

  echo "Waiting for sshd to come up..."
  # Дольше всех готовится сервер с файрволом: он ещё собирает пакеты.
  local tries=0
  until docker exec "$FIREWALL_NAME" test -e /ready >/dev/null 2>&1 || [ "$tries" -ge 90 ]; do
    tries=$((tries + 1))
    sleep 1
  done
  sleep 3

  if command -v sshpass >/dev/null; then
    cmd_test
  else
    echo
    echo "Containers are up. (sshpass not installed — skipping auto-verify."
    echo " Install with 'brew install sshpass' or connect manually, see header.)"
  fi
}

# existing: те из серверов, которые созданы
existing() {
  local server
  for server in sbx-alpine-1 sbx-alpine-2 sbx-alpine-3 "$FIREWALL_NAME" "$SYSTEMD_NAME" "$FIREWALLD_NAME" "$LOGIND_NAME" "$DOCKER_NAME"; do
    if docker container inspect "$server" >/dev/null 2>&1; then echo "$server"; fi
  done
}

# for_existing COMMAND...: выполнить команду docker над всеми созданными серверами
for_existing() {
  local servers
  servers="$(existing)"
  if [[ -z "$servers" ]]; then echo "There are no test servers."; return; fi
  # shellcheck disable=SC2086
  docker "$@" $servers
}

# -v убирает и безымянный том сервера с Docker: в нём лежат его образы.
cmd_down() { for_existing rm -f -v; }
cmd_stop() { for_existing stop; }
cmd_start() { for_existing start; }

cmd_status() {
  docker ps -a --filter "name=sbx-alpine" --filter "name=$SYSTEMD_NAME" --filter "name=$FIREWALLD_NAME" \
    --filter "name=$LOGIND_NAME" --filter "name=$DOCKER_NAME" \
    --format 'table {{.Names}}\t{{.Status}}\t{{.Ports}}'
}

cmd_test() {
  local port user
  for i in 1 2 3; do
    port="${PORTS[$((i-1))]}"
    echo "=== ssh localhost:${port} ==="
    if command -v sshpass >/dev/null; then
      sshpass -p "${PASSWORD}" ssh \
        -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
        -o ConnectTimeout=10 -p "$port" root@localhost \
        'echo "connected: user=$(whoami) host=$(hostname)"' 2>&1 | grep -v '^Warning:' || true
    else
      # Без sshpass пароль вводится вручную.
      ssh -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
        -o ConnectTimeout=10 -p "$port" root@localhost \
        'echo "connected: user=$(whoami) host=$(hostname)"' 2>&1 | grep -v '^Warning:' || true
    fi
    echo
  done
}

cmd_logs() {
  local n="${1:-}"
  [[ "$n" =~ ^[123]$ ]] || { echo "Usage: $0 logs [1|2|3]" >&2; exit 1; }
  docker logs --tail 50 "$(name "$n")"
}

cmd="${1:-help}"
case "$cmd" in
  up)     cmd_up ;;
  up-firewall) up_firewall ;;
  up-systemd) up_systemd ;;
  up-firewalld) up_firewalld ;;
  up-logind) up_logind ;;
  up-docker) up_docker ;;
  down)   cmd_down ;;
  stop)   cmd_stop ;;
  start)  cmd_start ;;
  status) cmd_status ;;
  test)   cmd_test ;;
  logs)   shift; cmd_logs "${1:-}" ;;
  help|-h|--help) sed -n '2,54p' "$0" | sed 's/^# \{0,1\}//' ;;
  *) echo "Unknown command: $cmd (see '$0 help')" >&2; exit 1 ;;
esac
