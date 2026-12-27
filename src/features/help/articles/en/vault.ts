/** Статья «Пароли и хранилище» на английском. Написана по спецификации credential-vault. */
import { heading, list, text, warning, type Blocks } from "../../article";

export const vault: Blocks = [
  text("The passwords of servers, the passphrases of keys and the sudo passwords are kept in one encrypted file on your computer. A master password opens it. The app does not copy key files: it only remembers where they are. A login through an agent keeps nothing here but the sudo password: {@connection}."),
  heading("The master password"),
  list(
    "The app asks you to think of one when you save the first password. It has at least eight characters.",
    "After that it asks for it when a saved password is needed, and remembers it while the vault is unlocked.",
    "You can change it, lock the vault or delete the passwords in the settings: {=settings.vaultOpen}.",
  ),
  warning("The master password cannot be recovered: the app does not keep it anywhere."),
  heading("Locking when the app is not used"),
  text("If the app is not used for 30 minutes, the vault locks itself. Keys, clicks and scrolling in the window of the app count; the time the computer sleeps is included. You can choose another time or “never” in the same place, in the field {=vault.autoLock.label}."),
  list(
    "Locking does not interrupt a running action: the vault locks after it. A saved command without an end holds the locking back until you stop it.",
    "A tunnel that has lost its connection after the locking does not come back by itself if its login needs a saved password. For permanent tunnels use a login through an agent or “never”.",
    "A section that reads the server through sudo with a password will need the master password. If you refuse, the section closes until you connect again, and the terminals stay.",
  ),
  heading("If you have forgotten it"),
  text("Press {=vault.reset.open}. The master password is not needed for this. All saved passwords are deleted for good, and the servers stay in the list: you will have to enter the passwords again."),
  heading("What is not interrupted"),
  text("Locking the vault, changing the master password and deleting the passwords do not close open connections, terminals and tunnels. A saved password is needed only for the next login."),
  heading("A deleted server"),
  text("The passwords of a server are erased together with it. If the vault is locked at that moment, they are erased when you open it."),
];
