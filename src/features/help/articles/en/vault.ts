/** Статья «Пароли и хранилище» на английском. Написана по спецификации credential-vault. */
import { heading, list, text, warning, type Blocks } from "../../article";

export const vault: Blocks = [
  text("The passwords of servers, the passphrases of keys and the sudo passwords are kept in one encrypted file on your computer. A master password opens it. The app does not copy key files: it only remembers where they are. A login through an agent keeps nothing here but the sudo password: {@connection}."),
  heading("The master password"),
  list(
    "The app asks you to think of one when you save the first password. It has at least eight characters.",
    "After that it asks for it once after every start, when a saved password is needed, and remembers it until it is closed.",
    "You can change it, lock the vault or delete the passwords in the settings: {=settings.vaultOpen}.",
  ),
  warning("The master password cannot be recovered: the app does not keep it anywhere."),
  heading("If you have forgotten it"),
  text("Press {=vault.reset.open}. The master password is not needed for this. All saved passwords are deleted for good, and the servers stay in the list: you will have to enter the passwords again."),
  heading("What is not interrupted"),
  text("Locking the vault, changing the master password and deleting the passwords do not close open connections, terminals and tunnels. A saved password is needed only for the next login."),
  heading("A deleted server"),
  text("The passwords of a server are erased together with it. If the vault is locked at that moment, they are erased when you open it."),
];
