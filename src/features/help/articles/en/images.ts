/** Статья «Образы» на английском. Написана по спецификации containers. */
import { list, text, type SectionArticle } from "../../article";

export const images: SectionArticle = {
  shows: [
    text("Docker or Podman is needed. Each row is one tag of an image: name, identifier, size and build date. An image without a name is marked {=containers.unnamed}."),
    text("While the screen is visible, the list is read again every 10 seconds. The table does not show which containers use an image."),
  ],
  changes: [
    list(
      "{=containers.actions.pull}: downloads to the server the image with the name and tag that you give.",
      "{=containers.actions.remove}: after confirmation removes the selected name with its tag. Other tags of the same image stay.",
    ),
    text("{=containers.actions.describe} changes nothing."),
  ],
  root: [text("Needed only if the user has no access to the program. Then the app reads and changes images through sudo, and every refresh of the open screen stays in its log. More: {@root}.")],
  risks: [
    list(
      "The app has no forced removal. If the program refused because a container was created from the image, the app says so.",
      "Downloading a large image can take long. It does not delay the reading of other screens.",
      "Images without a name can also be removed all at once in the {@maintenance} section.",
    ),
  ],
  undo: [text("A removed image can be downloaded again if it is in a registry. An image that was built on this server and sent nowhere has to be built again.")],
};
