/** Статья «Подключение и ключи хоста» на английском. Написана по спецификациям server-connection, host-keys, server-profiles. */
import { heading, list, text, warning, type Blocks } from "../../article";

export const connection: Blocks = [
  text("The app speaks SSH itself, without the `ssh` program. You can log in with a password or with a private key file. Keys from ssh-agent and from hardware tokens are not supported yet."),
  heading("The key of the server"),
  text("Before a password is sent, the app compares the key of the server with the file `~/.ssh/known_hosts` on your computer. The file is shared with the `ssh` command: a server it already trusts raises no question here, and the other way round."),
  list(
    "The server is unknown: the app shows the fingerprint of its key. Compare it with the one that the server itself or its provider shows, and only then agree.",
    "The key has changed: the app shows the earlier fingerprint and the new one. This happens after a server is reinstalled, but an intercepted connection looks the same.",
    "The key is marked as revoked in the file (`@revoked`): the app does not connect and does not offer to agree.",
  ),
  warning("If you do not know why the key has changed, do not replace it: the password would go to whoever answered in place of the server."),
  text("Replacing a key removes from `known_hosts` only the earlier keys of this address and port. The other lines do not change."),
  heading("Through another server"),
  text("If there is no direct way to a server, choose a jump server in its settings, in the field {=servers.form.jump}. Its key and login are checked in the same way."),
  heading("If the connection failed"),
  list(
    "The app names the step it stopped at: the address was not found, the server does not answer, refused the connection, rejected the login. The words of the server stand next to it.",
    "If a name has several addresses, the app tries them one by one. A rejected login is not repeated at another address.",
    "After several rejected logins a new OpenSSH stops accepting connections from your address for a while. Check the password or the key and wait a few minutes.",
  ),
  text("If a connection is lost, the screen says so and offers to connect again."),
];
