/** Статья «Обновления безопасности» на английском. Написана по спецификации security-updates. */
import { list, text, warning, type SectionArticle } from "../../article";

export const security: SectionArticle = {
  shows: [
    text("Security fixes that wait to be installed, automatic updates, support of the release and programs that work with old files. The screen refreshes on its own."),
    list(
      "The fixes come from the repository lists on the server. It does not know what was released after they were downloaded.",
      "Alpine with `apk` does not tell which upgrades close vulnerabilities.",
      "Automatic updates can be set up only for APT.",
    ),
  ],
  changes: [
    list(
      "{=security.fixes.install}: the app shows a plan in {@packages} and installs the packages after you agree.",
      "{=security.auto.switchOn} and {=security.auto.switchOff}: the APT schedule settings change in the file `/etc/apt/apt.conf.d/20auto-upgrades`.",
    ),
    text("The screen itself does not restart services or programs."),
  ],
  root: [
    text("The state is read without root. Installing and setting up need root. The app reads the processes of other users as root when the screen opens and with the button {=security.outdated.again}; without root only yours are checked. More in {@root}."),
  ],
  risks: [
    text("Before switching on, the app says that the server will install packages and restart services on its own, and whether it will reboot itself. After writing, it reads the effective settings again."),
    list(
      "If another file overrides the setting, the app names it.",
      "Held packages will not be upgraded on their own.",
      "A fix takes effect in a running program after it restarts, and in a part of the system after a reboot: {@maintenance}.",
    ),
    warning("If automatic reboot is configured on the server, it may reboot by itself after you switch the updates on."),
  ],
  undo: [
    list(
      "Automatic updates can be switched off. The server will go on downloading the lists.",
      "Switching on again does not bring back the previous installation interval, such as once a week: it writes a daily one.",
      "The app does not roll back installed fixes.",
    ),
  ],
};
