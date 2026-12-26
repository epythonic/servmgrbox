# Тестовый сервер sbx-debian-systemd: Debian с systemd, SSH, APT и журналом.
# Собирается и запускается через scripts/alpine-ssh-test-servers.sh; папка сборки —
# scripts/.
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
COPY debian-systemd/units/ /etc/systemd/system/
RUN systemctl enable zz-failed zz-running zz-wants-missing

# Единственный репозиторий APT — местный: тестам не нужна сеть, и ответ известен
# заранее. Те же пакеты у сценариев scripts/test-packages.sh.
COPY packages/make-apt-repo.sh /tmp/make-repo.sh
RUN sh /tmp/make-repo.sh && rm /tmp/make-repo.sh && apt-get install -y servmgrbox-demo=1.0

STOPSIGNAL SIGRTMIN+3
CMD ["/lib/systemd/systemd"]
