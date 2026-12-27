/** Статья «Сети контейнеров» на английском. Написана по спецификации containers. */
import { list, text, type SectionArticle } from "../../article";

export const containerNetworks: SectionArticle = {
  shows: [
    text("Docker or Podman is needed. For each network the name, the driver, the scope and the identifier are shown. The built-in networks of the program are marked as {=containers.builtin}."),
    text("While the screen is visible, the list is read again every 10 seconds. The table does not show which containers are connected to a network."),
  ],
  changes: [
    list(
      "{=containers.actions.createNetwork}: creates a network with the given name and the settings of the program itself. The subnet and the driver are not set here.",
      "{=containers.actions.remove}: after confirmation removes the network. Built-in networks do not have this button.",
    ),
    text("{=containers.actions.describe} changes nothing."),
  ],
  root: [text("Needed only if the user has no access to the program. Then the app works with networks through sudo, and every refresh of the open screen stays in its log. More: {@root}.")],
  risks: [
    list(
      "The app checks before creating whether the name is taken and then refuses.",
      "There is no forced removal. If the program refused because a container uses the network, the app says so.",
      "The networks of Compose projects are seen here too. Check by the name whose network you are removing.",
    ),
  ],
  undo: [text("A removed network can be created again with the same name, but its special settings do not come back. The network for a new container is chosen in the {@containers} section. The app cannot connect an existing container to a network.")],
};
