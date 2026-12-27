/** Слова, по которым раздел находят в палитре и в справке. */
import { groupOf, type SectionId } from "../sections";
import { dictionaries } from ".";

/** Другие слова, которыми называют разделы. */
const aliases: Partial<Record<SectionId, string>> = {
  overview: "dashboard главная",
  terminal: "shell ssh консоль",
  processes: "top htop kill",
  services: "systemd systemctl демоны",
  cron: "crontab расписание планировщик",
  packages: "apt apk пакетный менеджер установка программ",
  maintenance: "reboot перезагрузка выключение кэш",
  files: "sftp папки файлы",
  disk: "df du диск",
  containers: "docker podman",
  images: "docker podman",
  volumes: "docker podman",
  "container-networks": "docker podman",
  compose: "docker podman",
  sockets: "ports sockets connections ss netstat порты сокеты соединения",
  firewall: "ufw firewalld брандмауэр порты",
  tunnels: "forwarding socks5 проброс портов",
  users: "accounts sudo passwd учётные записи",
  "ssh-keys": "authorized_keys доступ",
  security: "updates apt обновления",
  logs: "journal syslog логи",
  commands: "scripts скрипты",
};

/** Все слова, по которым находится раздел: названия на обоих языках, группа и синонимы. */
export function sectionWords(id: SectionId): string {
  const group = groupOf(id);
  const names = Object.values(dictionaries).flatMap((messages) => [messages.sections[id], group ? messages.groups[group] : ""]);
  return [...names, aliases[id] ?? ""].join(" ");
}
