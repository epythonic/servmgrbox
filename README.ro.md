<div align="center">

<img src="docs/readme/banner.ro.svg" alt="servmgrbox: servere Linux prin SSH, într-o singură aplicație desktop" width="100%">

[English](README.md) · **Română** · [Русский](README.ru.md)

**Un panou de control desktop pentru macOS și Linux, pentru servere prin SSH.**

Aplicația rulează pe macOS și Linux și administrează servere Linux.<br/>
Nu trebuie instalat nimic pe servere: SSH este de ajuns.

[![Download](https://img.shields.io/badge/download-releases-1FB57A?style=flat-square)](https://github.com/epythonic/servmgrbox/releases)
![macOS | Linux](https://img.shields.io/badge/platforms-macOS%20%7C%20Linux-0B1F1A?style=flat-square)
[![MIT](https://img.shields.io/badge/license-MIT-FFC83D?style=flat-square)](LICENSE)

</div>

![Starea generală a unui server, cu un terminal dedesubt](docs/readme/screenshot-overview.png)

> [!WARNING]
> Proiectul este tânăr și a fost verificat mai ales pe servere de test în containere. Începeți cu un server pe care vă permiteți să îl pierdeți și păstrați o copie de rezervă și o altă cale de acces.

## Funcționalități

- **Conexiuni.** Parolă, cheie sau ssh-agent, un singur buton pentru trecerea unui server de la parolă la cheie, un lanț de servere intermediare, import din `~/.ssh/config`. O cheie de server nouă sau schimbată este arătată înainte ca legătura să continue.
- **Terminal și jurnale.** Într-un panou sub orice secțiune. Aplicația întreabă înainte de a închide un terminal în care rulează un program.
- **Starea serverului.** Procesor, memorie, discuri, procese, servicii și porturi deschise. Un singur clopoțel adună problemele tuturor serverelor conectate și spune ce s-a întâmplat în lipsa dumneavoastră.
- **Lista serverelor.** Grupuri, notițe și avertismente. Căutarea găsește unde se află un site, o bază de date sau un port, chiar și fără conectare.
- **Fișiere și discuri.** Răsfoire, editare, încărcare și descărcare prin SFTP; se vede ce ocupă spațiul.
- **Containere.** Docker, Podman și proiecte Docker Compose.
- **Administrare.** Pachete, cron, utilizatori, chei SSH, UFW și firewalld, actualizări de securitate, reporniri, comenzi salvate. O schimbare a firewallului care v-ar tăia accesul este anulată.
- **Tuneluri.** Locale, la distanță și SOCKS5, refăcute după pierderea legăturii.
- **Parole.** Doar pe calculatorul dumneavoastră, într-un fișier criptat cu o parolă principală.

Este gândită pentru Debian, Ubuntu, Fedora, RHEL, openSUSE, Arch și Alpine; pachetele sunt administrate prin APT și apk. Interfața și ajutorul încorporat sunt în engleză și rusă.

| Servere | Containere |
| --- | --- |
| ![Lista serverelor cu memoria, discul și încărcarea](docs/readme/screenshot-servers.png) | ![Containerele unui server](docs/readme/screenshot-containers.png) |

## Instalare

Descărcați fișierul de la [versiunile publicate](https://github.com/epythonic/servmgrbox/releases).

| Sistem | Fișier | Ce s-a verificat |
| --- | --- | --- |
| macOS 13 sau mai nou | `.dmg` | Funcționează pe Apple Silicon; pe Intel nu a fost pornită |
| Debian 12, Ubuntu 22.04 sau mai nou, x86_64 | `.deb`, versiune de probă | Se instalează și se deschide pe un ecran virtual; neverificată pe un desktop real |

- **macOS:** aplicația nu este semnată cu un certificat Apple, de aceea sistemul oprește prima pornire. Deschideți System Settings → Privacy & Security și apăsați „Open Anyway”.
- **Linux:** rulați `sudo apt install ./servmgrbox_<versiune>_amd64.deb` în dosarul cu fișierul.

Nu există program de instalare pentru Windows: nimeni nu a deschis încă aplicația acolo. Aplicația nu caută singură actualizări; versiunea nouă se instalează peste cea veche, iar serverele și parolele rămân. Ce se schimbă de la o versiune la alta este scris în [lista modificărilor](CHANGELOG.md) (în engleză).

## Construire din surse

Aveți nevoie de Node.js, Rust 1.89 sau mai nou și de [dependențele de sistem Tauri 2](https://v2.tauri.app/start/prerequisites/).

```bash
git clone https://github.com/epythonic/servmgrbox.git
cd servmgrbox
npm install
npm run tauri dev
```

Arhitectura, serverele de test, verificările și construirea programelor de instalare sunt descrise în [ghidul de dezvoltare](docs/DEVELOPMENT.md) (în engleză).

## Licență

Puteți folosi, modifica și distribui gratuit, inclusiv în scop comercial. Singura condiție: păstrați în fiecare copie [fișierul licenței](LICENSE) (MIT), cu linkul către acest proiect.
