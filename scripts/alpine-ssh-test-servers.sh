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
#   ./scripts/alpine-ssh-test-servers.sh test          # войти на каждый созданный сервер
#   ./scripts/alpine-ssh-test-servers.sh logs ИМЯ      # последние строки журнала сервера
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
HERE="$(cd "$(dirname "$0")" && pwd)"
SERVERS="sbx-alpine-1 sbx-alpine-2 sbx-alpine-3 sbx-alpine-fw sbx-debian-systemd sbx-docker sbx-debian-firewalld sbx-debian-logind"

# port_of ИМЯ: порт сервера на этом компьютере. Их же знают живые тесты.
port_of() {
  case "$1" in
    sbx-alpine-1) echo 2221 ;;
    sbx-alpine-2) echo 2222 ;;
    sbx-alpine-3) echo 2223 ;;
    sbx-alpine-fw) echo 2224 ;;
    sbx-debian-systemd) echo 2225 ;;
    sbx-docker) echo 2226 ;;
    sbx-debian-firewalld) echo 2227 ;;
    sbx-debian-logind) echo 2228 ;;
    *) echo "There is no test server called \"$1\". Known: $SERVERS" >&2; return 1 ;;
  esac
}

# launch ИМЯ АРГУМЕНТ...: создаёт контейнер заново. Остальное — аргументы
# `docker run`, образ и команда. Вместе с прежним контейнером уходит и его
# безымянный том: у сервера с Docker в нём лежат образы.
launch() {
  local name="$1"
  shift
  docker rm -f -v "$name" >/dev/null 2>&1 || true
  docker run -d --name "$name" -p "127.0.0.1:$(port_of "$name"):22" "$@" >/dev/null
}

# started ИМЯ [ЧТО УМЕЕТ]: сообщает о созданном сервере.
started() { echo "  [ok] $1  →  localhost:$(port_of "$1")${2:+  ($2)}"; }

# await СЕКУНДЫ КОМАНДА...: повторяет команду раз в секунду, пока она не удастся.
# Код 1 — не удалась за всё время.
await() {
  local left="$1"
  shift
  until "$@" >/dev/null 2>&1; do
    left=$((left - 1))
    [ "$left" -gt 0 ] || return 1
    sleep 1
  done
}

# Настройка контейнера: sshd с входом по паролю для root и ключи хоста. Своё
# значение ставится в начало файла: sshd берёт первое. Ещё cshuser с оболочкой
# tcsh: приложение должно работать и там, где оболочка не понимает POSIX sh.
# busybox-suid даёт обычным пользователям `crontab`, как на настоящем сервере.
setup_cmd() {
  cat <<EOF
apk add --no-cache openssh-server tcsh busybox-suid &&
adduser -D -s /bin/tcsh cshuser &&
printf 'root:%s\\ncshuser:%s\\n' '${PASSWORD}' '${PASSWORD}' | chpasswd &&
sed -i -e '1i PasswordAuthentication yes' -e '1i PermitRootLogin yes' /etc/ssh/sshd_config &&
ssh-keygen -A
EOF
}

# server_cmd SETUP: команда контейнера. Настройка выполняется один раз: после
# `stop` и `start` пользователи и ключи уже есть. sshd становится первым
# процессом.
server_cmd() {
  printf '[ -e /ready ] || { %s\ntouch /ready; } && exec /usr/sbin/sshd -D -e' "$1 &&"
}

# up_alpine НОМЕР: один из трёх обычных серверов.
up_alpine() {
  local name="sbx-alpine-$1"
  launch "$name" alpine:latest /bin/sh -c "$(server_cmd "$(setup_cmd)")"
  started "$name"
}

# Сервер с файрволом: та же настройка, UFW и право менять свой фильтр пакетов.
#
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
  launch sbx-alpine-fw --cap-add NET_ADMIN \
    -v "$HERE/packages/make-apk-repo.sh:/make-apk-repo.sh:ro" \
    alpine:latest /bin/sh -c "$(server_cmd "$(firewall_setup_cmd) && $(setup_cmd) && $(packages_setup_cmd)")"
  started sbx-alpine-fw "UFW, NET_ADMIN"
}

# up_debian ВИД ПАПКА УМЕЕТ ТЕРЯЕТСЯ АРГУМЕНТ...: сервер с systemd. Образ
# описан в debian-ВИД/Dockerfile и собирается из ПАПКИ. Собирается он каждый раз,
# но Docker хранит слои, и без изменений это около секунды; в первый раз нужна
# сеть. Не запустился — остальные серверы всё равно работают, а ТЕРЯЕТСЯ говорит,
# каких тестов не будет.
up_debian() {
  local name="sbx-debian-$1" image="servmgrbox-test-$1" file="$HERE/debian-$1/Dockerfile"
  local context="$2" features="$3" lost="$4"
  shift 4
  if docker build -q -t "$image" --build-arg "PASSWORD=${PASSWORD}" -f "$file" "$context" >/dev/null &&
    launch "$name" --cap-add SYS_ADMIN --security-opt writable-cgroups=true --cgroupns=private \
      --tmpfs /run --tmpfs /run/lock --tmpfs /tmp "$@" "$image"; then
    started "$name" "$features"
  else
    docker rm -f "$name" >/dev/null 2>&1 || true
    echo "  [--] $name did not start; this Docker may not know writable-cgroups." >&2
    echo "       $lost" >&2
  fi
}

up_systemd() {
  up_debian systemd "$HERE" "systemd, APT" "The live tests of services and packages will fail."
}

# Правилам firewalld нужно право NET_ADMIN.
up_firewalld() {
  up_debian firewalld "$HERE/debian-firewalld" "systemd, firewalld" \
    "The live tests of firewalld will be skipped." --cap-add NET_ADMIN
}

# Сервер, который перезагружают тесты «Обслуживания». Для systemd в контейнере
# перезагрузка и выключение — конец контейнера, и Docker запускает его снова.
up_logind() {
  up_debian logind "$HERE/debian-logind" "systemd, logind, can be rebooted" \
    "The live tests of reboots will be skipped." --restart always
}

# Сервер с настоящим Docker. Образ alpine:3 копируется внутрь с этого
# компьютера, чтобы тестам не нужна была сеть. TLS выключен: служба слушает только
# свой сокет.
up_docker() {
  local name=sbx-docker
  launch "$name" --privileged -e DOCKER_TLS_CERTDIR= --entrypoint /bin/sh docker:dind \
    -c "[ -e /ready ] || { $(setup_cmd) && touch /ready; } || exit 1; rm -f /var/run/docker.pid; dockerd-entrypoint.sh dockerd --host=unix:///var/run/docker.sock >/var/log/dockerd.log 2>&1 & exec /usr/sbin/sshd -D -e"
  if ! await 60 docker exec "$name" sh -c 'docker info && [ -e /ready ]'; then
    echo "  [--] $name did not start:" >&2
    docker exec "$name" tail -5 /var/log/dockerd.log >&2 || docker logs --tail 5 "$name" >&2
    return 1
  fi
  docker image inspect alpine:3 >/dev/null 2>&1 || docker pull -q alpine:3 >/dev/null
  docker save alpine:3 | docker exec -i "$name" docker load >/dev/null
  started "$name" "Docker, --privileged"
}

up() {
  docker info >/dev/null 2>&1 || { echo "Docker is not installed or not running." >&2; exit 1; }
  echo "Creating the test servers..."
  local number name
  for number in 1 2 3; do up_alpine "$number"; done
  up_firewall
  up_systemd
  up_firewalld
  up_logind
  echo "Waiting for the servers to get ready..."
  # Дольше всех готовится сервер с файрволом: он ещё собирает пакеты.
  for name in sbx-alpine-1 sbx-alpine-2 sbx-alpine-3 sbx-alpine-fw; do
    await 90 docker exec "$name" test -e /ready || { echo "  [--] $name is not ready" >&2; exit 1; }
  done
  check_logins
}

# existing: те из серверов, которые созданы.
existing() {
  local name
  for name in $SERVERS; do
    if docker container inspect "$name" >/dev/null 2>&1; then echo "$name"; fi
  done
}

# for_existing КОМАНДА...: выполняет команду docker над всеми созданными.
for_existing() {
  local names
  names="$(existing)"
  if [ -z "$names" ]; then echo "There are no test servers."; return; fi
  # shellcheck disable=SC2086
  docker "$@" $names
}

# log_in ИМЯ: входит на сервер паролем. Настройки и ключи ssh этого компьютера не
# участвуют: лишний ключ отнял бы попытку входа.
log_in() {
  sshpass -p "$PASSWORD" ssh -F /dev/null -p "$(port_of "$1")" \
    -o ConnectTimeout=10 -o LogLevel=ERROR -o PreferredAuthentications=password \
    -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null root@localhost true
}

# check_logins: пускает ли каждый работающий сервер. Код 1 — кто-то не пустил.
check_logins() {
  local name failed=0
  if ! command -v sshpass >/dev/null; then
    echo "The logins were not checked: sshpass is not installed (brew install sshpass)."
    return
  fi
  for name in $(existing); do
    if [ "$(docker container inspect -f '{{.State.Running}}' "$name")" != true ]; then
      echo "  [--] $name is stopped, its login was not checked"
      continue
    fi
    # sshd мог ещё не открыть порт.
    if await 15 log_in "$name"; then
      echo "  [ok] logged in to $name"
    else
      echo "  [--] $name does not let root in" >&2
      failed=1
    fi
  done
  return "$failed"
}

# show_help: пояснение в начале этого файла.
show_help() { awk 'NR > 1 { if (!/^#/) exit; sub(/^# ?/, ""); print }' "$0"; }

case "${1:-help}" in
  up) up ;;
  up-firewall) up_firewall ;;
  up-systemd) up_systemd ;;
  up-firewalld) up_firewalld ;;
  up-logind) up_logind ;;
  up-docker) up_docker ;;
  stop) for_existing stop ;;
  start) for_existing start ;;
  down) for_existing rm -f -v ;;
  status) docker ps -a --filter name=sbx- --format 'table {{.Names}}\t{{.Status}}\t{{.Ports}}' ;;
  test) check_logins ;;
  logs) port_of "${2:-}" >/dev/null && docker logs --tail 50 "$2" ;;
  help | -h | --help) show_help ;;
  *) echo "Unknown command: $1 (see '$0 help')" >&2; exit 1 ;;
esac
