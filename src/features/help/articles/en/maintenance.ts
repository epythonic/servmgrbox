/** Статья «Обслуживание» на английском. Написана по спецификации server-power и server-cleanup. */
import { list, text, warning, type SectionArticle } from "../../article";

export const maintenance: SectionArticle = {
  shows: [
    text("Reboot, shutdown and cleanups. The screen shows whether a reboot is needed and what anyone has scheduled, and refreshes itself."),
    text("Delaying needs systemd on the server. The button {=maintenance.cleanup.read} reads cleanup sizes."),
  ],
  changes: [
    list(
      "{=maintenance.power.reboot} and {=maintenance.power.powerOff}: at once or with a delay of 10 to 1440 minutes. The server keeps the delay itself, even without the app.",
      "{=maintenance.power.plan.cancel}: removes what is scheduled.",
      "{=maintenance.cleanup.clean}: removes old systemd journal records above a chosen size, downloaded package files, or nameless images and unused build cache.",
    ),
    text("A cleanup does not touch package lists, containers, volumes, networks or named images."),
  ],
  root: [
    text("Needed to reboot, shut down, cancel, check the return of access, and measure or clean the journal and package files. Images are cleaned through root only if Docker or Podman does not answer otherwise. See {@root}."),
  ],
  risks: [
    text("Before you agree, the app checks SSH settings and autostart, and names working users and programs that block shutdown. A busy package manager forbids a reboot."),
    text("The app waits up to 10 minutes for the server to boot anew, and you can wait longer."),
    warning("The check does not promise that the server will come back. A server that is off cannot be turned on from the app: you need the hosting panel or the button on it."),
  ],
  undo: [
    list(
      "What is scheduled can be cancelled before its time comes. A reboot or a shutdown that has started cannot be cancelled.",
      "Removed journal records cannot be brought back.",
      "Package files are downloaded again when needed. The app cannot restore removed images.",
    ),
  ],
};
