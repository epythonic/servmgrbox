/** Статья «Журналы» на английском. Написана по спецификации logs. */
import { list, text, type SectionArticle } from "../../article";

export const logs: SectionArticle = {
  shows: [
    text("One tab of the bottom panel shows one log: the system log, or that of a service, a container, a Compose project or a file. The log of a service exists only with systemd, the logs of containers and Compose with Docker or Podman."),
    list(
      "The panel shows the logs of one server, the one whose tab is chosen at the top. On other servers the reading goes on, and their list opens at the bottom of the window.",
      "The system log is taken from journald, and without it from the memory or the file of `syslogd`.",
      "First come the last lines, then new ones as they appear. {=logs.pause} stops only the display.",
      "The search goes through the received lines, not through the whole log on the server.",
      "A tab holds a limited amount of text. If old lines are dropped, their place says how many.",
    ),
  ],
  changes: [text("Nothing. The logs on the server are only read, and clearing the screen does not touch them. The reading command ends when you close the tab or the connection is lost.")],
  root: [
    text("If the user sees only their own records in the systemd journal and root is available, the app reads the journal as root through sudo. A closed file is opened and the list of files in `/var/log` is read the same way. Container logs also go through sudo if Docker or Podman requires root. More: {@root}."),
    text("Without root the app warns that only your records are shown. An empty answer then does not mean that there are no records."),
  ],
  risks: [
    list(
      "After a lost connection, following does not start by itself. If you resume it, a mark shows where lines may be missing.",
      "A file inside a container is read as the root of that container. The container must be running and must have a shell.",
    ),
  ],
  undo: [text("There is nothing to undo. Lines removed from the screen can be read again: change the number of last lines.")],
};
