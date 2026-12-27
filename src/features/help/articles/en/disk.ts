/** Статья «Место на диске» на английском. Написана по спецификации disk-usage. */
import { list, text, type SectionArticle } from "../../article";

export const disk: SectionArticle = {
  shows: [
    text("Server disks: how much is used and free and where they are mounted. The list refreshes on its own. A silent network folder is shown as not responding and does not hold back the others."),
    list(
      "{=disk.measure}: the app walks the selected disk or folder and shows the largest folders and files. The walk takes up to 10 minutes.",
      "Deleted files that processes still keep open are shown too: the space is freed when the process closes the file.",
      "{=disk.containers.read}: how much images, containers, volumes and the build cache take, as told by Docker or Podman.",
    ),
    text("If not everything was read or measured, the screen says so. The result of a measurement does not refresh on its own."),
  ],
  changes: [
    text("Nothing: the section does not delete or change files. But a measurement reads the disk and loads the server, so it starts only at your button."),
    text("The button {=disk.tree.open} opens a folder or a file in {@files}. Old journal records and nameless images are removed by {@maintenance}."),
  ],
  root: [
    text("The list of disks is read without root. A measurement runs as root if root can be had without asking you, including with the saved sudo password. Without root the closed folders and the processes of others are not counted, and the screen says so. If Docker or Podman answers only root, the container sizes are read through it. More in {@root}."),
  ],
  risks: [
    list(
      "A size is the space taken, not the length of a file.",
      "The walk does not leave the selected file system.",
      "{=disk.cancel} or a lost connection stops the walk on the server.",
      "An ordinary cleanup will not free everything that the container program calls reclaimable.",
    ),
  ],
  undo: [
    text("There is nothing to undo: the section changes nothing."),
  ],
};
