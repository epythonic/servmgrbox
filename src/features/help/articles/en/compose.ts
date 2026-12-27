/** Статья «Compose» на английском. Написана по спецификации compose. */
import { list, text, warning, type SectionArticle } from "../../article";

export const compose: SectionArticle = {
  shows: [
    text("Docker or Podman and a Compose program are needed. Running projects are recognized by their containers, projects that are not started by files in the home folder, `/opt`, `/srv` and `/var/www`."),
    text("While the screen is visible, the state of the projects is read again every 10 seconds. The search for files is not repeated on a schedule: start it with {=compose.toolbar.find}. It does not see folders closed to your user."),
  ],
  changes: [
    list(
      "{=compose.actions.up} or {=compose.actions.upNew}: after confirmation creates and recreates services from the files.",
      "{=compose.actions.rebuild}: after confirmation builds the images again and applies the files.",
      "{=compose.actions.pull}: downloads the images but does not change containers.",
      "{=compose.actions.stop} and {=compose.actions.restart}: after confirmation. The files are not applied.",
      "{=compose.actions.scale}: from 1 to 100 copies of one service. Extra copies are removed.",
      "{=compose.actions.down}: after confirmation removes containers and networks. Volumes, images and files stay.",
    ),
    text("Actions on one service do not touch the others."),
  ],
  root: [text("Needed if the user has no access to Docker or Podman or to the files of a project. Then the app uses sudo. In the first case every refresh of the screen also goes through sudo. More: {@root}.")],
  risks: [
    warning("When containers are recreated or removed, everything written inside them outside volumes is lost."),
    list(
      "Before applying the files the app names the services that will be created and recreated. If the set changes after the question, it asks again.",
      "Networks and volumes are not compared in advance. The program recreates a changed network and stops services for a while.",
      "The podman-compose program does not show in advance what will change. The app warns about that.",
      "The app does not start a new project that has the name of a running one.",
    ),
  ],
  undo: [
    list(
      "A stopped project is started with {=compose.actions.start}.",
      "The app does not roll back applied files. Return the earlier text of the file and apply it again. If your rights allow, you can do it in the {@files} section.",
      "Removed containers are created again by {=compose.actions.upNew}: from the files of the project folder. A special name and extra files of the earlier start may not be taken into account.",
      "If the search does not find the files of a project, it disappears from the list after removal. Then start it in the {@terminal} section.",
    ),
  ],
};
