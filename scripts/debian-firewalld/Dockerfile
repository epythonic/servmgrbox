# Тестовый сервер sbx-debian-firewalld: Debian с systemd, SSH и firewalld.
# Собирается и запускается через scripts/alpine-ssh-test-servers.sh.
FROM debian:12

ARG PASSWORD

# netbase нужен самому firewalld: без /etc/protocols он падает при запуске, а
# `systemctl enable --now firewalld` при этом отвечает кодом 0. iproute2 даёт
# `ip`, по которому находится интерфейс SSH-соединения; conntrack нужен тестам,
# чтобы начинать с чистой таблицей соединений. fwadmin пользуется
# sudo без пароля, plain прав не имеет: ему firewalld не отвечает.
RUN apt-get update \
  && apt-get install -y --no-install-recommends \
    systemd openssh-server firewalld nftables netbase iproute2 sudo python3 conntrack \
  && rm -rf /var/lib/apt/lists/* \
  && echo "root:$PASSWORD" | chpasswd \
  && useradd -m -s /bin/bash fwadmin && echo "fwadmin:$PASSWORD" | chpasswd \
  && useradd -m -s /bin/bash plain && echo "plain:$PASSWORD" | chpasswd \
  && echo 'fwadmin ALL=(ALL) NOPASSWD: ALL' > /etc/sudoers.d/servmgrbox-test \
  && chmod 440 /etc/sudoers.d/servmgrbox-test \
  && echo 'PermitRootLogin yes' > /etc/ssh/sshd_config.d/test.conf \
  && systemctl enable ssh \
  && systemctl disable firewalld

STOPSIGNAL SIGRTMIN+3
CMD ["/lib/systemd/systemd"]
