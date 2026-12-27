/** Статья «Обзор» на английском. Написана по спецификации overview. */
import { list, text, type SectionArticle } from "../../article";

export const overview: SectionArticle = {
  shows: [
    text("A summary of one server: the system and the kernel, the processor, memory and swap, disks, load, uptime, network interfaces and what the server has."),
    list(
      "While the overview is on the screen and the window is visible, the app reads it again every 5 seconds.",
      "The charts are built only from what was read while connected. After disconnecting they are erased.",
      "Of the disks, the one mounted at `/` and up to five of the fullest are shown. Images and layers of containers do not count as disks.",
      "What the server did not report is named unknown, not shown as zero.",
    ),
  ],
  changes: [text("Nothing. The overview only reads. The button {=overview.disks.more} opens the section {@disk}, and the button {=overview.network.ports} opens the section {@sockets}.")],
  root: [text("Not needed: the overview is read as the user of the connection and takes nothing through sudo.")],
  risks: [
    list(
      "If the next reading fails, the earlier data stays on the screen, marked as out of date. The app keeps trying.",
      "If the server rejected the login or you refused to answer a question about the connection, the app stops reading and disconnects.",
      "A network folder that stays silent is named as not answering. The rest is shown as usual.",
    ),
  ],
  undo: [text("There is nothing to undo: nothing changes on the server.")],
};
