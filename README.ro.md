<div align="center">

<img src="docs/readme/banner.ro.svg" alt="servmgrbox: servere Linux prin SSH, într-o singură aplicație desktop" width="100%">

[English](README.md) · **Română** · [Русский](README.ru.md)

<br/>

**Panou de control desktop pentru servere Linux, prin SSH.**

Terminal, fișiere, servicii, containere, loguri și tuneluri într-o singură fereastră.<br/>
Pe servere nu trebuie instalat nimic: ajunge SSH.

<br/>

![Stare](https://img.shields.io/badge/stare-%C3%AEn%20dezvoltare-1FB57A?style=flat-square)
![Platforme](https://img.shields.io/badge/platforme-macOS%20%7C%20Windows%20%7C%20Linux-0B1F1A?style=flat-square)
![Licență](https://img.shields.io/badge/licen%C8%9B%C4%83-MIT-FFC83D?style=flat-square)
![Rust](https://img.shields.io/badge/Rust-1.89%2B-B7410E?style=flat-square&logo=rust&logoColor=white)
![Tauri](https://img.shields.io/badge/Tauri-2-24C8DB?style=flat-square&logo=tauri&logoColor=white)
![TypeScript](https://img.shields.io/badge/TypeScript-6.0-3178C6?style=flat-square&logo=typescript&logoColor=white)
![Vite](https://img.shields.io/badge/Vite-8-646CFF?style=flat-square&logo=vite&logoColor=white)
![Vue](https://img.shields.io/badge/Vue-3.5-4FC08D?style=flat-square&logo=vuedotjs&logoColor=white)
![SQLite](https://img.shields.io/badge/SQLite-003B57?style=flat-square&logo=sqlite&logoColor=white)

[Funcții](#funcții) · [Cum funcționează](#cum-funcționează) · [Decizii](#decizii) · [Tehnologii](#tehnologii) · [Instalare](#instalare) · [Pornire rapidă](#pornire-rapidă) · [Dezvoltare](#dezvoltare) · [Structura](#structura) · [Foaie de parcurs](#foaie-de-parcurs) · [Licență](#licență)

</div>

---

> [!WARNING]
> Proiectul este tânăr. Erorile din secțiunea 1 a [raportului de audit](docs/AUDIT.md) (în rusă), care puteau duce la pierderea accesului sau a datelor, sunt remediate, dar aplicația a fost verificată mai ales pe servere de test în containere. Începeți cu un server pe care vă permiteți să-l pierdeți și păstrați o altă cale de acces și o copie de rezervă. Ce s-a verificat pe fiecare sistem este scris la [Instalare](#instalare).

## Funcții

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>Conectare</h3>
      Autentificare cu parolă, cheie sau prin ssh-agent, lanțuri de servere intermediare (bastion), import de hosturi din <code>~/.ssh/config</code>. O cheie de server nouă sau schimbată este afișată înainte de conectare.
    </td>
    <td width="50%" valign="top">
      <h3>Terminal</h3>
      Într-un panou de jos, lângă orice secțiune a aceluiași server. Terminalele celorlalte servere continuă să ruleze, iar lista lor se deschide în partea de jos a ferestrei. Înainte de închidere aplicația află ce rulează în terminal și nu întrerupe un program pe tăcute; mai multe linii lipite sunt arătate întâi.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <h3>Fișiere și discuri</h3>
      Răsfoirea și editarea fișierelor prin SFTP, încărcarea și descărcarea dosarelor, permisiuni și proprietari. Un ecran separat arată fiecare disc o singură dată și, la cerere, măsoară ce ocupă spațiul: dosare de orice adâncime, fișiere mari, fișiere șterse pe care un proces le mai ține deschise, Docker.
    </td>
    <td valign="top">
      <h3>Containere</h3>
      Docker și Podman: containere, imagini, volume, rețele, loguri și shell în container. Proiectele Docker Compose sunt găsite automat și pot fi gestionate în întregime sau pe servicii.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <h3>Starea serverului</h3>
      Procesor, memorie, discuri, rețea și încărcare pe un singur ecran, care se actualizează singur și desenează graficele din măsurători. Procese și servicii systemd. Porturi deschise: pe ce adrese așteaptă fiecare, ce program, serviciu sau container este în spatele lui și cine este conectat. Clopoțelul din antet adună problemele tuturor serverelor conectate, orice ar fi deschis: discuri, memorie, încărcare, servicii căzute, containere. Ce nu s-a putut verifica este numit, nu considerat sănătos. În lista serverelor se văd memoria, discul cel mai plin, încărcarea și timpul de funcționare al serverelor conectate, iar la celelalte — ultimele valori cunoscute, cu ora lor. Fiecare server are o fișă: cine răspunde, unde sunt copiile de rezervă, la ce să fii atent. Aplicația ține minte ce rulează pe server, iar căutarea găsește fără conectare unde este un site, o bază de date sau un port. Un singur buton parcurge toate serverele și actualizează aceste date. Lista serverelor se mută pe alt calculator într-un singur fișier criptat, fără parole.
    </td>
    <td valign="top">
      <h3>Loguri</h3>
      Jurnalul systemd sau syslogd, servicii, containere, Compose și fișiere în același panou, cu urmărire, pauză, căutare și severitate. Dacă unele înregistrări nu sunt vizibile sau pot lipsi linii, se spune acest lucru. După închidere nu rămâne nimic pe server.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <h3>Administrare</h3>
      Sarcini cron cu următoarele rulări și motivul pentru care o sarcină nu va porni. Chei SSH, cu răspunsul dacă serverul o acceptă pe fiecare. Pachete APT și apk: planul este arătat înainte de modificare, o ștergere care v-ar bloca accesul este refuzată, iar rezultatul se află chiar dacă legătura s-a întrerupt la jumătate. Repornire imediată sau amânată, cu răspunsul dacă SSH revine după ea și cu așteptarea până când serverul a pornit într-adevăr din nou. Curățarea jurnalului, a pachetelor descărcate și a resturilor de imagini. Utilizatori și grupuri, cu răspunsul dacă fiecare se poate autentifica; o modificare a propriului cont care v-ar bloca accesul este anulată. Reguli UFW și firewalld, unde o modificare care v-ar bloca accesul este anulată, actualizări disponibile, comenzi salvate, cu ieșirea afișată pe parcurs, oprire chiar pe server și rezultat exact.
    </td>
    <td valign="top">
      <h3>Tuneluri și secrete</h3>
      Tuneluri SSH locale și la distanță și un proxy SOCKS5: un tunel este numit activ doar când funcționează, spune de ce o conexiune nu a trecut și revine singur după ce legătura se pierde. Parolele rămân pe calculatorul dumneavoastră, într-un fișier criptat, protejat de o parolă principală, care se blochează singur când aplicația nu este folosită.
    </td>
  </tr>
  <tr>
    <td colspan="2" valign="top">
      <h3>Ajutor în aplicație</h3>
      Un articol despre fiecare secțiune, în rusă și engleză: ce se afișează, ce se schimbă pe server, când este nevoie de root, ce poate merge prost și cum se anulează. Se deschide lângă secțiune, are căutare și funcționează fără internet.
    </td>
  </tr>
</table>

Aplicația detectează ce există pe server și explică ce lipsește. Este gândită pentru Debian și Ubuntu, Fedora și RHEL, openSUSE, Arch și Alpine; gestionarea pachetelor funcționează cu APT și apk.

## Cum funcționează

### Arhitectura

```mermaid
flowchart LR
    U([Fereastra aplicației<br/>Vue 3, TypeScript, xterm.js]) -->|comenzi Tauri| B[Backend în Rust]
    B -->|evenimente: terminal, loguri, transferuri| U
    B --> D[(SQLite<br/>profiluri, tuneluri, comenzi)]
    B --> V[(Fișierul cu secrete<br/>Argon2id, AES-256-GCM)]
    B --> K[(~/.ssh/known_hosts)]
    B -->|SSH și SFTP| S([Server Linux])
    B -->|SSH| J[Server intermediar] -->|SSH| S
```

Interfața nu accesează direct rețeaua sau fișierele: totul trece prin comenzile backendului. Cererile obișnuite către un server folosesc o conexiune comună, iar terminalele, logurile în timp real și tunelurile își deschid propriile conexiuni. Lucrul de durată — transferul de fișiere, operațiile cu pachete, Compose, descărcarea imaginilor, comenzile rapide — merge pe o a doua conexiune și nu ține ecranele pe loc. Comenzile salvate au o a treia conexiune: ele nu au limită de timp.

Fiecare comandă trimisă unui server este o operație separată. O citire de care nu mai este nevoie se anulează singură; acțiunile și transferurile de fișiere așteaptă în coada serverului lor și nu se anulează când părăsiți ecranul. Lista operațiilor arată ce rulează, ce așteaptă și cum s-a încheiat fiecare, iar închiderea unei file sau a ferestrei în timp ce ceva rulează întreabă mai întâi.

### Conectare și drepturi

```mermaid
flowchart LR
    C([Conectare]) --> H{Cheia serverului<br/>este în known_hosts?}
    H -->|coincide| A[Autentificare cu parolă, cheie<br/>sau prin ssh-agent]
    H -->|nouă sau diferită| Q[Afișează amprenta<br/>și întreabă]
    Q -->|acceptată| A
    A --> P[Detectează ce are<br/>serverul]
    P --> R{Este nevoie de root?}
    R -->|nu| X([Execută comanda])
    R -->|da| Z[root, sudo fără parolă<br/>sau parola sudo salvată]
    Z --> X
```

Aplicația află dacă are nevoie de root înainte de a acționa, așa că o comandă care modifică ceva rulează o singură dată. Parola sudo este verificată mai întâi printr-o comandă separată; este trimisă prin stdin și nu apare în lista de procese a serverului. Argumentele comenzilor sunt protejate prin ghilimele, iar dimensiunea răspunsului este limitată.

Pentru salvarea fișierelor, pe server sunt necesare `sha256sum` și `stat`: ambele vin cu GNU coreutils și cu BusyBox. Shell-ul de autentificare al utilizatorului poate fi oricare, inclusiv csh. Cheile și cron nu au nevoie de programe suplimentare.

## Decizii

| Decizie | De ce | Compromis |
| --- | --- | --- |
| Fără agent pe server | Nimic de instalat, actualizat sau securizat: ajunge accesul SSH | Datele vin din rezultatul comenzilor, care diferă de la o distribuție la alta |
| Tauri 2 și Rust | O aplicație ușoară, pe webview-ul sistemului; SSH și secretele rămân în Rust | macOS, Windows și Linux au webview-uri diferite, deci interfața trebuie verificată pe fiecare |
| Toată interfața este din componente Vue 3, iar fiecare text se află într-un dicționar | O modificare pe un ecran nu strică altul, iar rusa și engleza rămân la fel de complete | Un text nou trebuie scris deodată în ambele limbi |
| Conexiune SSH proprie, prin libssh2 | Funcționează la fel pe orice sistem, chiar dacă `ssh` nu este instalat | Pentru autentificarea prin ssh-agent, o funcție din libssh2 este apelată direct, iar acesta este unul dintre cele două module ale proiectului cu `unsafe`; celălalt pune întrebarea înainte ca macOS să închidă aplicația. `~/.ssh/config` este citit după regulile OpenSSH, dar condițiile `Match` nu sunt evaluate, iar formularul spune acest lucru |
| `known_hosts` comun cu OpenSSH | Serverele deja cunoscute nu trebuie aprobate din nou | O greșeală în acest fișier afectează și comanda `ssh` obișnuită |
| Secretele într-un fișier criptat propriu | Funcționează la fel peste tot, iar fișierul este inutil fără parola principală | O parolă principală uitată nu poate fi recuperată: rămâne doar ștergerea tuturor parolelor salvate, pentru care nu este nevoie de ea |

## Tehnologii

| Nivel | Tehnologii |
| --- | --- |
| Aplicație | Tauri 2 |
| Backend | Rust 1.89+, `ssh2` (libssh2) |
| Interfață | Vue 3.5, Pinia, vue-i18n, TypeScript 6.0, Vite 8, xterm.js, CSS simplu |
| Stocare | SQLite (`rusqlite`), fișierul cu secrete: Argon2id și AES-256-GCM |
| Verificare | `tsc`, `cargo check`, `cargo test`, containere Alpine și Debian în Docker |

## Instalare

Fișierele gata făcute se află la [versiunile publicate](https://github.com/epythonic/servmgrbox/releases): programul de instalare pentru macOS și un `.deb` de probă pentru Linux, care se instalează cu `sudo apt install ./<fișier>`. Fișierul `.rpm`, AppImage și programul de instalare pentru Windows se construiesc din surse, așa cum este descris mai jos. Ce se schimbă de la o versiune la alta este scris în [lista modificărilor](CHANGELOG.md) (în rusă).

| Sistem | Fișier | Ce s-a verificat |
| --- | --- | --- |
| macOS 13 sau mai nou, Intel și Apple Silicon | `servmgrbox_<versiune>_universal.dmg` | Fereastra și lucrul cu serverele pe Apple Silicon; pe Intel nu a fost pornit |
| Linux x86_64 cu WebKitGTK 4.1: Debian 12 sau mai nou, Ubuntu 22.04 sau mai nou, Fedora | `.deb`, `.rpm`, `.AppImage` | Instalarea pe sisteme curate și fereastra pe un ecran virtual X11; neverificat pe un desktop real și pe Wayland |
| Windows 10 și 11, x64 | `servmgrbox_<versiune>_x64-setup.exe` | Neverificat: nimeni nu a deschis încă fereastra pe Windows, [lista de verificare](docs/WINDOWS-CHECK.md) (în rusă) așteaptă un om |

Aplicația nu este semnată cu certificate plătite, de aceea sistemul avertizează la prima pornire:

- **macOS** spune că nu poate verifica dezvoltatorul. Deschideți System Settings → Privacy & Security și apăsați „Open Anyway”.
- **Windows** afișează SmartScreen: „More info”, apoi „Run anyway”.

AppImage ia din sistem bibliotecile grafice (`libGLESv2`) și FUSE; fără FUSE porniți-l cu `--appimage-extract-and-run`.

Aveți încredere în fișier doar dacă aveți încredere în sursa lui. Lângă programul de instalare se află `SHA256SUMS`: `shasum -a 256 --ignore-missing -c SHA256SUMS` pe macOS, `sha256sum --ignore-missing -c SHA256SUMS` pe Linux, `Get-FileHash` în PowerShell.

Aplicația nu caută singură actualizări. Versiunea nouă se instalează peste cea veche, iar serverele și parolele rămân.

## Pornire rapidă

Aveți nevoie de Node.js, Rust 1.89 sau mai nou și de [dependențele de sistem Tauri 2](https://v2.tauri.app/start/prerequisites/).

```bash
git clone git@github.com:epythonic/servmgrbox.git
cd servmgrbox
npm install
npm run tauri dev
```

Prima pornire compilează toate dependențele Rust și durează câteva minute.

Pentru probe există trei servere Alpine de unică folosință, în Docker:

```bash
./scripts/alpine-ssh-test-servers.sh up
```

În aplicație, adăugați hostul `localhost` cu portul `2221`, `2222` sau `2223`, utilizatorul `root` și parola `servmgrbox123`. Aceeași comandă cu `down` șterge serverele.

Serverul cu un Docker real în interior se pornește separat, pentru că are nevoie de un container cu drepturi depline (`--privileged`): `./scripts/alpine-ssh-test-servers.sh up-docker`, portul `2226`, același utilizator și aceeași parolă. Comanda `up` pornește și un server cu UFW (portul `2224`), unul cu systemd și firewalld (portul `2227`) și unul care poate fi repornit (portul `2228`).

Programele de instalare sunt construite de scripturi, rezultatul ajunge în `release/`:

```bash
./scripts/release/build-macos.sh    # macOS, necesită ambele ținte Rust: aarch64- și x86_64-apple-darwin
./scripts/release/build-linux.sh    # Linux, în Docker, pe orice sistem
```

Programul de instalare pentru Windows este construit de `release-windows.yml` în GitHub Actions, care pornește doar manual.

## Dezvoltare

```bash
npm run check                                            # linter, teste și build pentru interfață, verificarea Rust
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings   # linter Rust, ca în CI
cargo test --manifest-path src-tauri/Cargo.toml          # teste unitare Rust
cargo test --manifest-path src-tauri/Cargo.toml -- --ignored live   # teste pe serverele SSH de test
./scripts/test-remote-writes.sh                          # scripturile de scriere pe server, în Docker
./scripts/test-firewall.sh                               # scripturile de firewall și efectul regulilor, în Docker
./scripts/test-accounts.sh                               # scripturile pentru utilizatori și autentificări reale, în Docker
./scripts/test-access.sh                                 # scripturile care verifică drepturile din timp, în Docker
./scripts/test-commands.sh                               # scriptul care rulează comenzile salvate, în Docker
./scripts/test-packages.sh                               # scripturile pentru pachete cu APT și apk reale, în Docker
```

Testele automate acoperă deocamdată doar o parte din cod. `test-remote-writes.sh` rulează scripturile care înlocuiesc fișiere pe server în containere Alpine și Debian de unică folosință; prima rulare descarcă imaginile. Testele cu `--ignored live` au nevoie de serverele de test: `./scripts/alpine-ssh-test-servers.sh up`; fără `up-docker`, testele pentru containere sunt sărite și anunță acest lucru.

Carcasa, dialogurile și mesajele interfeței se verifică în browser, cu un backend simulat: rulați `npm run dev` și deschideți <http://127.0.0.1:1420/scripts/ui-scenarios/>. Rezultatul apare în colțul paginii. O adresă cu `#cron` sau cu numele altei secțiuni rulează doar scenariile acesteia, iar `#shared` — pe cele ale carcasei; în file separate rulează în același timp. Funcțiile care nu au nevoie de fereastră sunt verificate de `npm test`, iar limitele dintre straturi de `npm run lint`. Restul verificați-l pe serverele de test.

Profilurile și secretele se află în dosarul de date al aplicației, pe macOS `~/Library/Application Support/io.github.epythonic.servmgrbox`. Serverbox, aplicația originală, își ține datele în alt dosar, așa că cele două nu se influențează.

Logourile sunt în `docs/brand/`, pictogramele aplicației în `src-tauri/icons/`, iar logoul din fereastră este `src/app-icon.svg`.

## Structura

```text
servmgrbox/
├── src/                      # interfața
│   ├── main.ts               # punctul de intrare
│   ├── app/                  # carcasa: antet, filele serverelor, arborele secțiunilor, panoul de jos, paleta, bara operațiilor
│   ├── features/             # secțiuni: sumarul, fișierele, serviciile, containerele, terminalul, jurnalele, lista și formularul serverelor, seiful de parole, setări, ajutor
│   ├── shared/               # comenzile backendului și tipurile răspunsurilor, sesiunile serverelor, coada operațiilor, componente comune, funcții, dicționare ru și en
│   └── styles/               # teme și stiluri de bază
├── src-tauri/
│   ├── src/
│   │   ├── lib.rs            # comenzi Tauri, erori, fereastră
│   │   ├── ssh.rs            # conexiuni, verificarea cheii serverului, executarea comenzilor
│   │   ├── command_guard.rs  # granița din jurul comenzilor: o panică devine răspuns
│   │   ├── dial.rs           # adresele serverului pe rând, portul local, memoria autentificărilor respinse
│   │   ├── server_path.rs    # calea de pe server: aceeași pe orice sistem rulează aplicația
│   │   ├── server_files.rs   # SFTP: singurul loc unde calea de pe server ajunge în bibliotecă
│   │   ├── ssh_agent.rs      # dialogul cu ssh-agent: cheile și semnăturile lui
│   │   ├── agent_login.rs    # autentificarea pe server cu semnătura agentului
│   │   ├── quit_request.rs   # întrebarea înainte ca macOS să închidă aplicația
│   │   ├── known_hosts.rs    # fișierul cu cheile serverelor, comun cu OpenSSH
│   │   ├── sudo.rs           # rularea comenzilor ca root, verificarea parolei sudo
│   │   ├── container_runtime.rs  # Docker sau Podman și drepturile necesare
│   │   ├── remote_write.rs   # înlocuirea sigură a fișierelor pe server
│   │   ├── scripts/          # scripturi POSIX sh care rulează pe server
│   │   ├── file_failure.rs   # motivul pentru care o acțiune asupra unui fișier a fost refuzată
│   │   ├── container_failure.rs  # motivul pentru care o acțiune asupra unui container a fost refuzată
│   │   ├── container_items.rs # citirea și interpretarea containerelor, comune pentru containere și Compose
│   │   ├── compose_target.rs # din ce este alcătuit un proiect Compose și ce program îl gestionează
│   │   ├── compose_failure.rs # motivul pentru care o acțiune asupra unui proiect Compose a fost refuzată
│   │   ├── unit_list.rs      # lista serviciilor systemd, comună pentru servicii și inventar
│   │   ├── socket_items.rs   # porturile deschise și conexiunile nucleului, comune pentru porturi și inventar
│   │   ├── script_output.rs  # împărțirea rezultatului unui script de pe server în secțiuni
│   │   ├── file_editor.rs    # editorul de fișiere: citirea și salvarea textului
│   │   ├── file_transfer.rs  # încărcarea și descărcarea fișierelor și dosarelor
│   │   ├── cron_jobs.rs      # sarcini cron: lista, modificarea crontab, ce fișiere sare cron
│   │   ├── cron_failure.rs   # motivul pentru care citirea sau modificarea crontab a fost refuzată
│   │   ├── cron_schedule.rs  # verificarea programărilor cron, descrierea lor și următoarele rulări
│   │   ├── authorized_keys.rs # chei SSH: lista, dacă o cheie este acceptată, adăugarea și ștergerea
│   │   ├── key_failure.rs    # motivul pentru care citirea sau modificarea cheilor SSH a fost refuzată
│   │   ├── overview.rs       # conectarea și sumarul
│   │   ├── problems.rs       # faptele pentru centrul de probleme: discuri, memorie, încărcare, servicii, containere, remedieri
│   │   ├── memory_load.rs    # memoria și încărcarea; comun pentru sumar și centrul de probleme
│   │   ├── processes.rs      # procese: încărcarea curentă din /proc, detalii, încheierea unuia
│   │   ├── process_failure.rs # motivul pentru care un proces nu a primit semnalul
│   │   ├── process_group.rs  # al cui este procesul: un serviciu systemd sau un container
│   │   ├── services.rs       # servicii systemd
│   │   ├── packages.rs       # pachete APT și apk: lista, planul, modificarea după plan și rezultatul ei
│   │   ├── package_failure.rs # motivul pentru care o acțiune asupra pachetelor a fost refuzată
│   │   ├── package_upgrades.rs # ce se poate actualiza și ce actualizări închid vulnerabilități; comun cu actualizările de securitate
│   │   ├── tunnel_failure.rs # motivul pentru care un tunel nu poate fi folosit
│   │   ├── saved_commands.rs # comenzi salvate: rularea, ieșirea pe parcurs, oprirea, rezultatul
│   │   ├── command_failure.rs # motivul pentru care o comandă nu a fost salvată sau rulată
│   │   ├── utf8_stream.rs    # text din octeți care sosesc pe porțiuni
│   │   ├── kernel_address.rs # adresele în forma în care le scrie nucleul Linux
│   │   ├── containers.rs     # containere, imagini, volume și rețele Docker și Podman
│   │   ├── logs.rs           # de unde și cu ce comandă se citește un jurnal, fișierele de jurnal
│   │   ├── journal_access.rs # dacă utilizatorul conexiunii vede tot jurnalul systemd; comun cu serviciile
│   │   ├── log_failure.rs    # de ce un jurnal nu este arătat
│   │   ├── sockets.rs        # porturi deschise, ale cui sunt, și conexiuni, din /proc/net
│   │   ├── file_browser.rs   # lista fișierelor și acțiuni asupra lor
│   │   ├── firewall.rs       # firewall: starea, regulile, modificări cu revenire automată
│   │   ├── firewall_failure.rs # motivul pentru care citirea sau modificarea firewallului a fost refuzată
│   │   ├── accounts.rs       # utilizatori și grupuri: cine se poate autentifica, creare, modificări, contul propriu
│   │   ├── account_failure.rs # motivul pentru care citirea sau modificarea utilizatorilor a fost refuzată
│   │   ├── compose.rs        # proiecte Docker Compose
│   │   ├── power.rs          # repornirea și oprirea: planul, accesul după ele, semnul unei porniri noi
│   │   ├── cleanup.rs        # curățări gata făcute: jurnalul, fișierele pachetelor, resturile de imagini
│   │   ├── reboot_need.rs    # dacă este nevoie de repornire și de ce; comun cu pachetele
│   │   ├── ssh_config_check.rs # dacă sshd pornește cu setările sale; comun cu serviciile
│   │   ├── security.rs       # actualizări de securitate: ce așteaptă instalarea, actualizări automate, programe cu fișiere vechi
│   │   ├── security_failure.rs # motivul pentru care actualizările automate nu au fost modificate
│   │   ├── disk.rs           # spațiul pe disc: măsurarea unui dosar, fișiere șterse încă deschise, containere
│   │   ├── file_systems.rs   # sistemele de fișiere, fiecare o singură dată; comune cu sumarul
│   │   ├── long_session.rs   # sesiunile SSH proprii ale terminalelor și jurnalelor
│   │   ├── terminal.rs       # terminale: intrare și ieșire, ce rulează într-unul
│   │   ├── terminal_failure.rs # de ce nu s-a deschis un terminal
│   │   ├── log_stream.rs     # urmărirea unui jurnal
│   │   ├── tunnels.rs        # tuneluri și SOCKS5: sesiuni SSH comune, stare, reconectare
│   │   ├── servers.rs        # serverele salvate: salvare, copiere, ștergere, ce conexiuni închide o modificare
│   │   ├── server_failure.rs # motivul pentru care un server nu a fost salvat
│   │   ├── ssh_config.rs     # ~/.ssh/config după regulile OpenSSH
│   │   ├── private_keys.rs   # ce este fișierul ales drept cheie și dacă are nevoie de frază
│   │   ├── credential_failure.rs # motivul pentru care seiful de parole nu a fost deschis sau modificat
│   │   ├── sealed_file.rs    # un fișier criptat cu o parolă: seiful și lista serverelor
│   │   ├── server_list_file.rs # lista serverelor într-un fișier: export, previzualizare, import
│   │   ├── server_list_failure.rs # motivul pentru care lista serverelor nu a fost exportată sau importată
│   │   ├── credentials.rs    # secrete criptate
│   │   ├── server_summaries.rs # ultima stare cunoscută a serverelor; se uită odată cu adresa
│   │   ├── inventory.rs      # inventarul serverelor și vizitele care îl actualizează: sistem, site-uri, containere, servicii, porturi
│   │   ├── migrations.rs     # actualizarea schemei bazei de date, pas cu pas
│   │   ├── workspace.rs      # filele deschise și setările de aspect
│   │   ├── storage.rs        # SQLite
│   │   └── models.rs         # modele de date
│   └── icons/                # pictogramele aplicației
├── scripts/                  # servere SSH de test, verificarea scripturilor de scriere în Docker, scenarii de interfață, construirea programelor de instalare (`release/`)
└── docs/
    ├── AUDIT.md              # erorile găsite și planul de lucru (în rusă)
    ├── brand/                # logouri, simbol, imagini pentru linkuri
    └── readme/               # bannere README în trei limbi
```

## Foaie de parcurs

- [x] Auditul codului original
- [x] Curățenie, logo și README proprii
- [x] Nume și identificator proprii
- [x] Actualizarea dependențelor cu vulnerabilități cunoscute
- [x] Remedierea erorilor care pot duce la pierderea accesului sau a datelor
- [x] SOCKS5 pe macOS
- [ ] Teste automate și CI
- [x] Împărțirea `providers.rs` în module
- [x] Mutarea interfeței pe Vue 3
- [x] Programe de instalare proprii

Detaliile și ordinea lucrărilor sunt în [raportul de audit](docs/AUDIT.md).

## Licență

[MIT](LICENSE). Proiectul se bazează pe Serverbox 1.0.7; autorii codului original sunt indicați în fișierul licenței.
