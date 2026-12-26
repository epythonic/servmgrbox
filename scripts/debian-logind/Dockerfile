# Тестовый сервер sbx-debian-logind: Debian с systemd, D-Bus и logind. Он держит
# срок перезагрузки, как обычный сервер, и после неё возвращается: контейнер
# запускается заново. Собирается и запускается через
# scripts/alpine-ssh-test-servers.sh.
FROM debian:12

ARG PASSWORD

# systemd-sysv даёт программу shutdown, libpam-systemd — сеансы logind.
RUN apt-get update \
  && apt-get install -y --no-install-recommends \
    systemd systemd-sysv dbus libpam-systemd procps openssh-server sudo

# fwadmin пользуется sudo без пароля, у plain прав нет.
RUN echo "root:$PASSWORD" | chpasswd \
  && for name in fwadmin plain; do useradd -m -s /bin/bash "$name" && echo "$name:$PASSWORD" | chpasswd; done \
  && echo 'fwadmin ALL=(ALL) NOPASSWD: ALL' > /etc/sudoers.d/servmgrbox-test \
  && chmod 440 /etc/sudoers.d/servmgrbox-test \
  && printf 'PermitRootLogin yes\nPasswordAuthentication yes\n' > /etc/ssh/sshd_config.d/test.conf \
  && systemctl enable ssh

STOPSIGNAL SIGRTMIN+3
CMD ["/lib/systemd/systemd"]
