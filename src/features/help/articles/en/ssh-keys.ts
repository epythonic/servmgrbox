/** Статья «SSH-ключи» на английском. Написана по спецификациям authorized-keys и ssh-key-setup. */
import { heading, list, text, warning, type SectionArticle } from "../../article";

export const sshKeys: SectionArticle = {
  shows: [
    text("The keys from the `~/.ssh/authorized_keys` file of the user you connected with: kind, SHA-256 fingerprint, comment, restrictions and whether the key lets you in. Keys of other users are not here."),
    list(
      "The answer about each key follows from the rules of sshd and the settings of the server, the app makes no trial login.",
      "If the server does not run OpenSSH, the app does not say whether a key lets you in.",
      "Keys from other files and from `AuthorizedKeysCommand` are not shown.",
      "While the screen is open, the list is read again every 30 seconds.",
    ),
  ],
  changes: [
    list(
      "{=keys.add}: appends one line. If there is no file, creates it and the `~/.ssh` folder with access for the owner only. The same key is not added twice.",
      "{=keys.actions.remove}: after a question, takes out the line of this key. Identical lines are taken out together.",
    ),
    text("The other lines do not change. If the file changed on the server during the edit, nothing is written."),
    heading("From a password to a key"),
    text("{=keys.switch.title}: the button is there as long as the app logs in to the server with a password. The window shows the keys of this computer and of the agent and offers to create a new one."),
    list(
      "The public part of the key is appended to the same file. The private part stays on the computer.",
      "The app logs in with the new key once and runs an empty command. Only then does it change the way to log in in the settings of the server and connect again.",
      "If the login failed, the app goes on using the password, and the added line is taken out. A key that was on the server before stays.",
      "A new key is written to the `~/.ssh` folder of the computer as two files. The files that were there do not change.",
      "The password on the server and the saved passwords do not change.",
    ),
  ],
  root: [text("Keys are read and changed without root. Only root sees the sshd settings: the app reads them through sudo when the section is first opened in a session and at your request. Without root they are called unknown.")],
  risks: [
    warning("By removing the last working key you can lose access to the server. The app checks this against the file on the server and asks separately."),
    list(
      "The key that the app logged in with is marked, and removing it needs your consent. The open connection does not break after that.",
      "If that key could not be identified, the question warns that the one being removed may be it.",
      "The app does not try to log in with a key added by {=keys.add}. Check the login yourself before you remove the old one.",
      "If the connection was lost during the switch to a key, its line may have stayed on the server. The window names the file.",
      "A key without a passphrase lets in anyone who gets its file. A forgotten passphrase cannot be recovered: log in with the password.",
      "A private key pasted by mistake is taken out of the field by the form and is not sent anywhere.",
    ),
  ],
  undo: [
    list(
      "An added key can be removed.",
      "After the switch to a key you can go back to the password in the settings of the server: the saved password is still there.",
      "A removed key can be added again, but you need its public part, for example from the `.pub` file, and its former options. The app keeps no copy.",
      "If writing fails, the app puts the previous file back. If that does not work, it names the path of a copy on the server.",
    ),
  ],
};
