# Тестовый сервер sbx-debian-systemd: Debian с systemd, SSH, APT и журналом.
# Собирается и запускается через scripts/alpine-ssh-test-servers.sh.
FROM debian:12

ARG PASSWORD

RUN apt-get update \
  && apt-get install -y --no-install-recommends systemd openssh-server \
  && echo "root:$PASSWORD" | chpasswd \
  && echo 'PermitRootLogin yes' > /etc/ssh/sshd_config.d/test.conf \
  && systemctl enable ssh

# zz-failed упала, zz-running работает, а zz-wants-missing упоминает службу,
# которой нет. Имена в конце алфавита: так видно, что упавшая стоит первой не
# из-за имени.
COPY units/ /etc/systemd/system/
RUN systemctl enable zz-failed zz-running zz-wants-missing

# Единственный репозиторий APT — местный, с одним пакетом двух версий. Тестам
# не нужна сеть, и ответ известен заранее.
COPY make-repo.sh /tmp/make-repo.sh
RUN sh /tmp/make-repo.sh && rm /tmp/make-repo.sh

STOPSIGNAL SIGRTMIN+3
CMD ["/lib/systemd/systemd"]
