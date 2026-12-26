/** Статья «Тома» на английском. Написана по спецификации containers. */
import { list, text, warning, type SectionArticle } from "../../article";

export const volumes: SectionArticle = {
  shows: [
    text("Docker or Podman is needed. For each volume the name, the driver, the folder on the server and whether any container uses it are shown. If the program did not report that, it says {=containers.noData}."),
    text("While the screen is visible, the list is read again every 10 seconds. The contents and sizes of volumes are not shown here. For the space taken by containers and volumes see the {@disk} section."),
  ],
  changes: [
    list(
      "{=containers.actions.createVolume}: creates a volume with the given name. The app checks in advance whether the name is taken and then refuses.",
      "{=containers.actions.remove}: after confirmation removes the volume together with its data.",
    ),
    text("{=containers.actions.describe} changes nothing."),
  ],
  root: [text("Needed only if the user has no access to the program. Then the app works with volumes through sudo, and every refresh of the open screen stays in its log. More: {@root}.")],
  risks: [
    warning("The data of a removed volume cannot be restored. A mark that a volume is not used does not mean that its data is not needed."),
    text("The app has no forced removal. If the program refused because a container uses the volume, the app says so."),
  ],
  undo: [text("A removal cannot be undone, and the app makes no copies of volumes. A new volume with the same name does not bring the old data back. A volume created by mistake can be removed.")],
};
