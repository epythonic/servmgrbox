/** Статья «Службы» на английском. Написана по спецификации services. */
import { list, text, warning, type SectionArticle } from "../../article";

export const services: SectionArticle = {
  shows: [
    text("systemd is required. The installed services are shown, stopped ones too: the state, the autostart and the description. Failed services come first."),
    text("While this section and the window are visible, the list is refreshed every 10 seconds. The details of a service have the main process, memory, the start command and the last lines of its log."),
  ],
  changes: [
    list(
      "{=services.actions.start}, {=services.actions.stop}, {=services.actions.restart}: change whether the service runs now, not its autostart.",
      "{=services.actions.reload}: the service reads its settings again. The button is there only if the service can do that.",
      "{=services.actions.enable}, {=services.actions.disable}: change whether it starts with the server. A running service keeps running.",
    ),
    text("The app asks you to confirm stopping and turning off the autostart. The action runs once, and the app reads the state of the service after it."),
  ],
  root: [text("All actions run as root. The list is read without it. The app reads the log in the details as root if the user sees only their own records. It does not do that when refreshing on a schedule. More: {@root}.")],
  risks: [
    warning("The service through which you are connected is marked in the list. If you stop it or turn off its autostart, logging in by SSH may become impossible. The app asks separately."),
    list(
      "Before restarting this service or reloading its settings, the app checks the SSH settings if the server allows it. With an error in them the action is not run.",
      "The app does not check whether other services matter for access.",
      "A service may fail after the app has already read its state.",
      "An interrupted action may still have been carried out.",
    ),
  ],
  undo: [text("A stopped service can be started, a turned-off autostart turned on. A restart cannot be undone. If SSH access is lost, the console of the server at its provider or its keyboard will help.")],
};
