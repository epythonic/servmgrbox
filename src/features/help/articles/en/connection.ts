/** Статья «Подключение и ключи хоста» на английском. Написана по спецификациям server-connection, host-keys, server-profiles, agent-login. */
import { heading, list, text, warning, type Blocks } from "../../article";

export const connection: Blocks = [
  text("The app speaks SSH itself, without the `ssh` program. You can log in with a password, with a private key file or through ssh-agent. To move a server from a password to a key, use the button {=keys.switch.title} in the section {@ssh-keys}."),
  heading("Through an agent"),
  text("An agent is a program that keeps private keys and signs the login itself: `ssh-agent`, a password manager, the service of a hardware key. The app gets only the signature, and such a login needs no master password."),
  list(
    "You choose the key, and only this one is offered to the server. Trying every key would use up the attempts, and the server would close your address for a while.",
    "Without an address the app talks to the same agent as the `ssh` command. Enter another address in the field {=servers.agent.address}.",
    "The agent may ask for a confirmation. The app waits for it up to a minute, and you can cancel the waiting. Every terminal, log and tunnel logs in on its own, so there may be several questions.",
    "If the agent is not available, is locked, declined or did not answer, the app does not repeat the login by itself: connect again.",
    "FIDO keys (`sk-ssh-ed25519`, `sk-ecdsa`) work only through an agent. The app does not use SSH certificates.",
    "The app does not give the server access to the agent.",
  ),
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
    "After several failed logins a new OpenSSH stops accepting connections from your address for a while. It counts a login the agent did not sign as failed too. Check what you log in with and wait a few minutes.",
  ),
  heading("If the server rejected the login"),
  text("The server does not say what exactly was wrong. The connect card shows who you logged in as, what with, and what the server accepts, and its buttons open the form right at the field to correct. Nothing changes until you save the form."),
  list(
    "Check the username. To a user that does not exist the server answers the same way as to a wrong password.",
    "Many servers do not let `root` log in: use an ordinary user.",
    "To log in with a key, its public part must be in the file `~/.ssh/authorized_keys` of this user on the server.",
    "If the server does not accept the chosen way, the app sends it neither the password nor the key, and offers another way if the server named one.",
    "The app does not support a login with a second factor, for example with a one-time code, or with both a key and a password. A server that needs both names only the first one beforehand.",
    "If a jump host rejected the login, all of this is about that host, and its form is the one that opens.",
  ),
  text("If a connection is lost, the screen says so and offers to connect again."),
];
