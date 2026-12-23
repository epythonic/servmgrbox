#!/usr/bin/env bash
#
# =============================================================================
# Alpine SSH Test Servers — spin up temporary Docker-based Alpine servers
# for testing servmgrbox's multi-server features.
#
# What it does:
#   - Creates 3 Alpine containers with OpenSSH server installed
#   - Password authentication (keys NOT set up)
#   - Non-standard SSH ports on the host (2221/2222/2223 → 22 in container)
#   - Optionally verifies connectivity with a real SSH password login
#
# -----------------------------------------------------------------------------
# USAGE
#   ./scripts/alpine-ssh-test-servers.sh up       # start all 3 servers (+ verify), the firewall and the systemd server
#   ./scripts/alpine-ssh-test-servers.sh up-firewall   # (re)create only the firewall server
#   ./scripts/alpine-ssh-test-servers.sh up-systemd    # (re)create only the systemd server
#   ./scripts/alpine-ssh-test-servers.sh down     # stop and remove all 3
#   ./scripts/alpine-ssh-test-servers.sh stop     # stop only (keeps containers)
#   ./scripts/alpine-ssh-test-servers.sh start    # start previously stopped ones
#   ./scripts/alpine-ssh-test-servers.sh status   # show container + port status
#   ./scripts/alpine-ssh-test-servers.sh test     # SSH into each server, run a cmd
#   ./scripts/alpine-ssh-test-servers.sh logs N   # show sshd logs for server N (1|2|3)
#   ./scripts/alpine-ssh-test-servers.sh help     # this help
#
# -----------------------------------------------------------------------------
# CONNECTION DETAILS (all servers identical)
#   Host:      localhost
#   Ports:     2221, 2222, 2223   (never port 22)
#   User:      root
#   Password:  servmgrbox123
#   Also:      cshuser (login shell tcsh), same password
#
#   A fourth server, sbx-alpine-fw on port 2224, has UFW installed and the
#   NET_ADMIN capability: the live firewall tests enable and disable UFW on
#   it. It is separate so that a firewall test cannot cut off the others.
#
#   A fifth server, sbx-debian-systemd on port 2225, runs Debian with systemd,
#   APT and the journal: the live tests of services, packages and system logs
#   need them. Root with the same password. It works without --privileged but
#   needs a Docker that knows `writable-cgroups` (tested with 29.10). Its image
#   is described in scripts/debian-systemd/.
#
#   Connect manually:
#     ssh -p 2221 root@localhost
#     ssh -p 2222 root@localhost
#     ssh -p 2223 root@localhost
#
#   Connect with a password flag (requires sshpass, `brew install sshpass`):
#     sshpass -p 'servmgrbox123' ssh -p 2221 root@localhost
#
#   For servmgrbox: add each server as host "localhost", user "root",
#   password "servmgrbox123", port 2221 / 2222 / 2223.
#
# -----------------------------------------------------------------------------
# STOPPING / REMOVING
#   Stop (keep for later `start`):
#     ./scripts/alpine-ssh-test-servers.sh stop
#     # or: docker stop sbx-alpine-1 sbx-alpine-2 sbx-alpine-3
#
#   Remove (stop + delete — they hold no persistent state):
#     ./scripts/alpine-ssh-test-servers.sh down
#     # or: docker rm -f sbx-alpine-1 sbx-alpine-2 sbx-alpine-3
#
#   Clean stale known_hosts entries after a recreate (if host keys change):
#     ssh-keygen -R "[localhost]:2221"
#     ssh-keygen -R "[localhost]:2222"
#     ssh-keygen -R "[localhost]:2223"
#
# -----------------------------------------------------------------------------
# NOTES / TROUBLESHOOTING
#   - Containers are disposable: state (files, installed pkgs) is lost on
#     `down`. Nothing is persisted to volumes.
#   - There is NO init system: if a container is stopped by the host,
#     `start` will bring it back up (it re-runs the full setup command).
#     If a container EXITS on its own, just run `up` again.
#   - `up` always recreates fresh (safe to re-run at any time).
#   - Password auth only: sshd is configured with
#       PasswordAuthentication yes
#       PermitRootLogin yes
#     Host keys are generated at boot (ssh-keygen -A), so keys rotate on
#     every `up` — clear known_hosts entries if SSH warns about a changed
#     host key.
#   - Requires: docker (running), and for the automatic `test` step:
#     sshpass (`brew install sshpass`).
#
# =============================================================================

set -euo pipefail

PASSWORD="servmgrbox123"
IMAGES=("alpine:latest" "alpine:latest" "alpine:latest")
PORTS=(2221 2222 2223)

name() { echo "sbx-alpine-$1"; }

# The container entrypoint: install sshd, set root password, enable password
# auth + root login, generate host keys, run sshd in the foreground.
# Also adds `cshuser`, whose login shell is tcsh: the app must work for users
# whose shell does not speak POSIX sh.
# busybox-suid lets users other than root run `crontab`, as they can on a real
# server.
setup_cmd() {
  cat <<EOF
apk add --no-cache openssh-server tcsh busybox-suid &&
echo 'root:${PASSWORD}' | chpasswd &&
adduser -D -s /bin/tcsh cshuser &&
echo 'cshuser:${PASSWORD}' | chpasswd &&
sed -i 's/^#\?PasswordAuthentication.*/PasswordAuthentication yes/' /etc/ssh/sshd_config &&
sed -i 's/^#\?PermitRootLogin.*/PermitRootLogin yes/' /etc/ssh/sshd_config &&
ssh-keygen -A &&
/usr/sbin/sshd -D -e
EOF
}

up_one() {
  local i="$1"
  docker rm -f "$(name "$i")" >/dev/null 2>&1 || true
  docker run -d --name "$(name "$i")" -p "${PORTS[$((i-1))]}:22" \
    "${IMAGES[$((i-1))]}" /bin/sh -c "$(setup_cmd)" >/dev/null
  echo "  [ok] $(name "$i")  →  localhost:${PORTS[$((i-1))]}"
}

# The firewall server: the same setup plus ufw, with the capability that
# lets a container change its own packet filter.
FIREWALL_NAME="sbx-alpine-fw"
FIREWALL_PORT=2224

# Besides ufw the firewall server gets sudo and three users, so that the tests
# can run the firewall script the way a real server does: fwadmin uses sudo
# without a password, fwpass with one. `use_pty` is on because that is the
# setting under which sudo hangs up background processes when it exits, and
# fwpass gets no sudo ticket at all (timestamp_timeout=0): the script must
# not depend on one. fwshell may run only the shell without a password: the app
# must notice that and not send the password at all. sudo writes a log, which
# shows how many wrong passwords it has seen.
#
# This server also has a host certificate, which must not look like a changed
# key, and forwards connections, so that it can be tested as a bastion. The
# penalty for frequent connections is off: the host key tests connect many times
# without signing in. Its clock runs at UTC+5:30, so that a cron forecast made in
# UTC is noticed.
firewall_setup_cmd() {
  cat <<EOF
apk add --no-cache ufw sudo openssh-server tzdata &&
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

up_firewall() {
  docker rm -f "$FIREWALL_NAME" >/dev/null 2>&1 || true
  docker run -d --name "$FIREWALL_NAME" --cap-add NET_ADMIN -p "${FIREWALL_PORT}:22" \
    alpine:latest /bin/sh -c "$(firewall_setup_cmd) && $(setup_cmd)" >/dev/null
  echo "  [ok] $FIREWALL_NAME  →  localhost:${FIREWALL_PORT}  (UFW, NET_ADMIN)"
}

# The systemd server. The image is rebuilt when its description changes; Docker
# keeps the layers, so an unchanged one costs a second.
SYSTEMD_NAME="sbx-debian-systemd"
SYSTEMD_PORT=2225
SYSTEMD_IMAGE="servmgrbox-test-systemd"

up_systemd() {
  docker rm -f "$SYSTEMD_NAME" >/dev/null 2>&1 || true
  if docker build -q -t "$SYSTEMD_IMAGE" --build-arg "PASSWORD=${PASSWORD}" \
      "$(dirname "$0")/debian-systemd" >/dev/null &&
    docker run -d --name "$SYSTEMD_NAME" -p "${SYSTEMD_PORT}:22" \
      --cap-add SYS_ADMIN --security-opt writable-cgroups=true --cgroupns=private \
      --tmpfs /run --tmpfs /run/lock --tmpfs /tmp "$SYSTEMD_IMAGE" >/dev/null; then
    echo "  [ok] $SYSTEMD_NAME  →  localhost:${SYSTEMD_PORT}  (systemd, APT)"
  else
    docker rm -f "$SYSTEMD_NAME" >/dev/null 2>&1 || true
    echo "  [--] $SYSTEMD_NAME did not start; this Docker may not know writable-cgroups." >&2
    echo "       The live tests of services and packages will fail, the others will not." >&2
  fi
}

cmd_up() {
  command -v docker >/dev/null || { echo "ERROR: docker not found" >&2; exit 1; }
  docker info >/dev/null 2>&1 || { echo "ERROR: docker daemon not running" >&2; exit 1; }

  echo "Creating 3 Alpine SSH servers..."
  for i in 1 2 3; do up_one "$i"; done
  up_firewall
  up_systemd

  echo "Waiting for sshd to come up..."
  sleep 8

  if command -v sshpass >/dev/null; then
    cmd_test
  else
    echo
    echo "Containers are up. (sshpass not installed — skipping auto-verify."
    echo " Install with 'brew install sshpass' or connect manually, see header.)"
  fi
}

cmd_down() {
  docker rm -f sbx-alpine-1 sbx-alpine-2 sbx-alpine-3 "$FIREWALL_NAME" "$SYSTEMD_NAME" 2>/dev/null \
    && echo "Removed sbx-alpine-1/2/3, $FIREWALL_NAME and $SYSTEMD_NAME" \
    || echo "Nothing to remove."
}

cmd_stop() { docker stop sbx-alpine-1 sbx-alpine-2 sbx-alpine-3 "$FIREWALL_NAME" "$SYSTEMD_NAME" 2>/dev/null || echo "Nothing to stop."; }
cmd_start() { docker start sbx-alpine-1 sbx-alpine-2 sbx-alpine-3 "$FIREWALL_NAME" "$SYSTEMD_NAME" 2>/dev/null || echo "Nothing to start."; }

cmd_status() {
  docker ps -a --filter "name=sbx-alpine" --filter "name=$SYSTEMD_NAME" \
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
      # Fallback: prompt for password interactively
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
  down)   cmd_down ;;
  stop)   cmd_stop ;;
  start)  cmd_start ;;
  status) cmd_status ;;
  test)   cmd_test ;;
  logs)   shift; cmd_logs "${1:-}" ;;
  help|-h|--help) sed -n '2,68p' "$0" | sed 's/^# \{0,1\}//' ;;
  *) echo "Unknown command: $cmd (see '$0 help')" >&2; exit 1 ;;
esac
