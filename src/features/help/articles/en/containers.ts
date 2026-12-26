/** Статья «Контейнеры» на английском. Написана по спецификации containers. */
import { list, text, warning, type SectionArticle } from "../../article";

export const containers: SectionArticle = {
  shows: [
    text("Docker or Podman is needed. The containers of one of these programs are shown: state, image, ports, load. If only one of them is available without root, that one is chosen."),
    text("While the screen is visible, the list is read again every 10 seconds. {=containers.actions.details} show the command, volumes, networks, names of variables and the last 200 lines of the log."),
  ],
  changes: [
    list(
      "{=containers.actions.start}, {=containers.actions.pause} and {=containers.actions.unpause} are done at once.",
      "{=containers.actions.stop} and {=containers.actions.restart}: the app asks for confirmation first.",
      "{=containers.actions.remove}: only for a container that is not running, and after confirmation. Volumes and the image stay.",
      "{=containers.actions.create}: creates a container and starts it at once. An image that is not on the server is downloaded.",
    ),
    text("{=containers.actions.terminal} opens a shell inside a running container, and your commands change it. {=containers.actions.logs} only reads."),
  ],
  root: [
    text("If the user has no access to the program, the app reaches it through sudo. Then every refresh of the open screen also goes through sudo and stays in its log. More: {@root}."),
    text("A terminal in a container cannot use a sudo password: it needs direct access to the program or sudo without a password."),
  ],
  risks: [
    warning("Removing a container erases the files written inside it outside volumes. A container marked {=containers.create.removeOnExit} removes itself when it ends, also when you stop it."),
    list(
      "After a start or a restart the app waits a second and reads the state. A container can fail later too: see its log.",
      "While a container is being created, the values of variables are visible in the process list of the server.",
      "The rules of the {@firewall} section do not close the ports published by Docker containers.",
      "{=containers.actions.describe} also shows the values of variables, passwords included.",
    ),
  ],
  undo: [
    list(
      "A stopped container can be started, a paused one resumed.",
      "A removed container cannot be brought back. You can create it again, but you have to enter the settings yourself.",
      "The settings of an existing container cannot be changed in this section.",
    ),
  ],
};
