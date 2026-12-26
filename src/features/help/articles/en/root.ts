/** Статья «Root и sudo» на английском. Написана по спецификациям command-privileges и server-problems. */
import { heading, list, text, warning, type Blocks } from "../../article";

export const root: Blocks = [
  text("The app works as the user you connected with. It takes root rights only for what cannot be done without them."),
  heading("Where the rights come from"),
  list(
    "You are connected as root: sudo is not needed.",
    "The user may use sudo without a password: the app uses it.",
    "sudo asks for a password: the sudo password saved in the settings of the server is needed, in the field {=servers.form.sudo}.",
    "None of this is there: the action does not start, and the app says that it needs root rights.",
  ),
  heading("How the app decides"),
  list(
    "Before an action it checks whether the rights are enough, and this check changes nothing.",
    "An action runs once. If it ends with an error, the app shows the error and does not try again as root.",
    "It may read the same thing as root: a log, a file or a list that the user is refused.",
    "If the saved sudo password is not accepted, the action does not start.",
  ),
  heading("What stays on the server"),
  text("sudo usually writes every command of its own into the log of the server. So the check for problems, which runs by itself, does without root, and what cannot be learned that way is called not checked. A screen that can show nothing without root, such as {@firewall}, reads again through sudo while it is open."),
  warning("A sudo password gives full rights on the server. The app passes it only to the sudo program and only through its input: it does not appear in the list of processes or in messages."),
];
