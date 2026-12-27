/** Статья «Операции» на английском. Написана по спецификации operations. */
import { heading, list, text, warning, type Blocks } from "../../article";

export const operations: Blocks = [
  text("Everything the app does on servers is an operation. The bottom line shows how many are running and how many wait. Press {=operations.open} to see each of them, to cancel one or to read how it ended."),
  heading("In what order"),
  list(
    "Actions on one server run one at a time, in the order you started them. Different servers do not wait for each other.",
    "Long work — file transfers, packages, Compose, pulling an image, saved commands — does not hold back the screens and short actions.",
    "Going to another section or tab does not interrupt an action.",
  ),
  heading("Cancelling"),
  list(
    "The operation is still waiting: nothing was run on the server.",
    "The operation is already running: the app asks whether to interrupt it. The command may have finished by then, and the app says so.",
  ),
  warning("An interrupted action can leave the server halfway. Look at its state before you repeat it."),
  heading("If the connection is lost"),
  text("The app does not repeat an action that changes something. If the answer is lost, the outcome is called unknown until the server can tell it."),
  heading("Outcomes"),
  text("A failed or unknown outcome stays in the list with the name of the server until you close it. Before a tab is closed or a server is disconnected, the app asks if the server has unfinished work."),
  heading("When you close the app"),
  text("If anything is open, the app asks once and names all of it: unsaved text, running actions, programs in terminals, tunnels, an update of the inventory and the connected servers. If nothing is open, it closes without a question."),
  text("On macOS connections alone do not hold logging out, restarting or shutting down: the app closes by itself. It still asks about text, actions, programs and tunnels, and a refusal cancels the logout."),
];
