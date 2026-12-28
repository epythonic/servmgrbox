# Checking on Windows

The unit tests and the installer build run in GitHub Actions (`release-windows.yml`, started by hand), but they do not see the window. Until a person has gone through this list on a real computer, the README says that nobody has opened the app on Windows.

You need Windows 10 or 11 (x64), the installer and a Linux server you can afford to lose: `./scripts/alpine-ssh-test-servers.sh up` on another computer of the network will do.

| Step | What to do | What should happen |
| --- | --- | --- |
| 1 | Run the installer, then the app | SmartScreen warns about an unknown publisher; after “More info” and “Run anyway” the app is installed and opens. The window is in the middle of the screen |
| 2 | Drag the window by its header, resize it by an edge and a corner, maximize, minimize and close it with the buttons on the right | The window obeys; a maximized one does not cover the taskbar |
| 3 | Add a server with a password, choose a master password, accept the key | The overview opens. `%USERPROFILE%\.ssh\known_hosts` has a line for the server |
| 4 | Files: open a file, change it, save it | The file on the server has changed, and no `.servmgrbox-…` is left next to it |
| 5 | Files: upload a folder with subfolders, with the button and by dragging | The server has the same subfolders and no names with a backslash |
| 6 | On the server: `mkdir -p /root/t/a && cd /root/t && touch a/b 'a\b' "$(printf 'caf\351')"`. Open the folder, delete `a\b` | The folder opens and one skipped entry is mentioned; the deletion is refused with an explanation, `a/b` is still there |
| 7 | Download a folder with a file named `a:b`, then `a:b` itself together with another file. Delete a folder that contains `a\b` | A refusal with an explanation every time; no file under another name appears, the other file is downloaded, the folder on the server is intact |
| 8 | Terminal: `vim`, the arrow keys, pasting several lines, Ctrl+C, resizing the window | Everything works, and text pasted into a shell is shown first |
| 9 | A SOCKS5 tunnel on `127.0.0.1:1080`, `curl.exe --socks5 127.0.0.1:1080 http://example.com` | The answer arrives. If Windows Firewall asks for permission, write that down |
| 10 | Change the master password, close the app, open it again, connect | The new password works; there are no `.tmp` files next to `servmgrbox.credentials` in `%LOCALAPPDATA%\io.github.epythonic.servmgrbox` |
| 11 | Both languages, both themes, display scale 100% and 150% | No label is cut off, and the font is the same as on macOS |
| 12 | Start the `ssh-agent` service (`Set-Service ssh-agent -StartupType Manual; Start-Service ssh-agent`) and add a key with `ssh-add`. In the server form choose the login “Through an agent” and the key, connect, open a terminal | The key is in the list and the login works. After `Stop-Service ssh-agent` the form and the connection say that the agent is unavailable |

If something does not match, write it down in `docs/AUDIT.md`: the number of the step, the version of Windows and what really happened.
