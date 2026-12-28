/** Статья «Файлы» на английском. Написана по спецификациям file-browser и remote-files. */
import { list, text, warning, type SectionArticle } from "../../article";

export const files: SectionArticle = {
  shows: [
    text("The contents of a folder on the server: name, size, modification time, owner, permissions and the target of a link. The app reads the folder over SFTP as your user, when you move and after its own actions. The screen does not refresh on a schedule."),
    list(
      "Sizes of folders are not shown: the {@disk} section shows the space on disk.",
      "Of a very large folder the first 50,000 entries are read, and the screen says so.",
      "Entries whose names are not UTF-8 are not listed, only counted.",
    ),
  ],
  changes: [
    list(
      "{=files.toolbar.create} and {=files.selection.rename} do not replace what already has that name.",
      "{=files.toolbar.upload}: the files go into the open folder. Before replacing existing ones the app asks.",
      "{=files.editor.save}: the file is replaced as a whole and keeps its owner and permissions. If it has changed on the server, the app asks first.",
      "{=files.selection.access}: changes the selected entries, not the contents of folders. Permissions of symbolic links are not changed.",
      "{=files.selection.delete}: removes files and folders with everything in them. For a link only the link itself is removed.",
    ),
    text("{=files.selection.download} changes nothing on the server. An existing file on your computer is not replaced."),
  ],
  root: [text("Only to change the owner or the group. Everything else is done with the rights of your user: the screen does not open a folder that is closed to it. More: {@root}.")],
  risks: [
    warning("A removal and the replacement of files by an upload cannot be reverted: the app keeps no trash and no earlier versions. It refuses to remove only the root `/` and does not protect `/etc` or other system folders."),
    list(
      "Removing and uploading a folder go one entry at a time. After a cancel or an error a part is already removed or uploaded.",
      "A downloaded folder appears on the computer only when all of it has arrived. A folder with a link to another folder, a pipe, a socket or a device inside is neither downloaded nor uploaded: the app names what is in the way.",
      "Changing only the owner clears the setuid and setgid bits of a file.",
      "The editor opens only UTF-8 text up to 5 MB with one kind of line endings. It does not check that the settings in the file are correct.",
      "If the connection is lost while saving, the app says that the outcome is unknown. Check the file on the server.",
    ),
  ],
  undo: [
    list(
      "A renamed entry can be renamed back.",
      "Permissions and the owner can be set again, but the app does not remember the earlier values.",
      "A save from the editor cannot be undone. If it is still open after a failure, your text stays in it.",
      "Before a dangerous edit, save a copy with {=files.selection.download}: you can return it by an upload.",
    ),
  ],
};
