/** Статья «Сохранённые команды» на английском. Написана по спецификации saved-commands. */
import { list, text, warning, type SectionArticle } from "../../article";

export const commands: SectionArticle = {
  shows: [
    text("The commands of this server and those shared by all servers, with the full text and the last run. They are stored on this computer without encryption: do not write passwords into them."),
    text("The screen does not refresh on a schedule. The output of a running command appears as it runs."),
  ],
  changes: [
    list(
      "The run button executes on this server exactly the text that is shown. What it changes depends on the command itself.",
      "The command gets no input. For those that wait for an answer or take the whole screen, there is the button {=commands.details.terminal}.",
      "{=commands.details.edit} and {=commands.details.remove} change only the list in the app. A shared command changes or disappears for all servers.",
    ),
  ],
  root: [text("Only for a command marked {=commands.form.asRoot}. If the rights cannot be obtained, it does not run. More: {@root}.")],
  risks: [
    warning("The app does not check what a command does. The mark {=commands.form.ask} makes you confirm every run: set it on dangerous commands."),
    list(
      "A code other than zero is shown as it is.",
      "{=commands.details.stop}: the app asks the command and the processes it started to finish, and after three seconds kills them. Processes that moved to another group are not affected.",
      "Leaving the screen or losing the connection does not stop the command. After a lost connection the outcome is unknown, and the app does not run the command again.",
      "If the output is too large, its end is kept.",
    ),
  ],
  undo: [text("The app does not undo what a command has done: stopping also leaves everything already done. A command removed from the list has to be typed again.")],
};
