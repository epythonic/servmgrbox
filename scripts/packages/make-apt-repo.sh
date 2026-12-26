# Создаёт местный репозиторий APT с нарочно неудобными пакетами pt-* и с
# servmgrbox-demo. Остальные источники убираются, поэтому сеть тестам не нужна и
# ответ известен заранее. Запускается от root только при сборке образа: у
# сценариев scripts/test-packages.sh и у сервера sbx-debian-systemd.
#
#   pt-lib 1.0, 2.0    с файлом настроек; нужен pt-app
#   pt-app 1.0, 2.0    зависит от pt-lib
#   pt-grow 1.0, 2.0   версии 2.0 нужен новый пакет pt-extra
#   pt-held 1.0, 2.0   сценарии удерживают его на 1.0
#   pt-foe             конфликтует с pt-app
#   pt-ess, pt-prot    помечены обязательными
#   pt-slow            настраивается восемь секунд и пишет в /var/log/pt-slow
#   pt-bad             не настраивается, пока нет /etc/pt-allow
#   pt-c++             имя кончается знаком, который для APT означает действие
#
# Второй репозиторий — источник исправлений безопасности (выпуск
# stable-security), как у Debian и Ubuntu:
#
#   pt-fix 1.1         исправление; обычный источник уже предлагает 2.0
#   pt-only 1.1        исправление, поверх которого ничего не вышло
#   pt-break 1.1       исправление, которое конфликтует с pt-rival
#   pt-pin 2.0         исправление; в обычном источнике 1.0 и 1.1, а сценарии
#                      не пускают 2.0 настройками APT
set -e
repo=/srv/repo
fixes=/srv/fixes
mkdir -p "$repo"
cd "$repo"

# build NAME VERSION [CONTROL_LINES] [POSTINST] [SETTINGS] [PREINST]: собрать
# пакет и вписать его в список репозитория
build() {
  tree=$(mktemp -d)
  chmod 755 "$tree"
  mkdir -p "$tree/DEBIAN" "$tree/usr/share/$1"
  echo "$2" > "$tree/usr/share/$1/version"
  {
    printf 'Package: %s\nVersion: %s\nArchitecture: all\n' "$1" "$2"
    printf 'Maintainer: Test <test@example.com>\nInstalled-Size: 10\n'
    if [ -n "$3" ]; then printf '%b\n' "$3"; fi
    printf 'Homepage: https://example.com/%s\n' "$1"
    printf 'Description: Test package - with a dash\n A longer text.\n .\n And its second part.\n'
  } > "$tree/DEBIAN/control"
  if [ -n "$4" ]; then
    printf '#!/bin/sh\nset -e\n%b\n' "$4" > "$tree/DEBIAN/postinst"
    chmod 755 "$tree/DEBIAN/postinst"
  fi
  if [ -n "$6" ]; then
    printf '#!/bin/sh\n%b\n' "$6" > "$tree/DEBIAN/preinst"
    chmod 755 "$tree/DEBIAN/preinst"
  fi
  if [ -n "$5" ]; then
    mkdir -p "$tree/etc/$1"
    echo "$5" > "$tree/etc/$1/main.conf"
    echo "/etc/$1/main.conf" > "$tree/DEBIAN/conffiles"
  fi
  dpkg-deb -b "$tree" "$1_$2.deb" >/dev/null
  {
    cat "$tree/DEBIAN/control"
    echo "Filename: ./$1_$2.deb"
    echo "Size: $(stat -c %s "$1_$2.deb")"
    echo "SHA256: $(sha256sum < "$1_$2.deb" | cut -d ' ' -f 1)"
    echo
  } >> Packages
  rm -r "$tree"
}

slow='for i in 1 2 3 4 5 6 7 8; do echo "step $i"; echo "$i" >> /var/log/pt-slow; sleep 1; done\necho finished >> /var/log/pt-slow'
: > Packages
build pt-lib 1.0 "" "" "color=red"
build pt-lib 2.0 "" "" "color=blue"
build pt-app 1.0 "Depends: pt-lib"
build pt-app 2.0 "Depends: pt-lib (>= 2.0)"
build pt-grow 1.0
build pt-grow 2.0 "Depends: pt-extra"
build pt-extra 1.0
build pt-held 1.0
build pt-held 2.0
build pt-foe 1.0 "Conflicts: pt-app"
build pt-ess 1.0 "Essential: yes"
build pt-prot 1.0 "Protected: yes\nImportant: yes"
build pt-slow 1.0 "" "$slow"
build pt-bad 1.0 "" '[ -e /etc/pt-allow ] || { echo "cannot start" >&2; exit 3; }'
build pt-half 1.0 "" "" "" '[ ! -e /etc/pt-half-slow ] || sleep 30'
build pt-c++ 1.0
build servmgrbox-demo 1.0
build servmgrbox-demo 2.0
build pt-fix 1.0
build pt-fix 2.0
build pt-only 1.0
build pt-break 1.0
build pt-rival 1.0
build pt-pin 1.0
build pt-pin 1.1

# Имя выпуска APT берёт из Release, поэтому этому репозиторию нужна настоящая
# раскладка с суммами. Date — сегодня: источник живой.
lists=$fixes/dists/stable-security/main/binary-$(dpkg --print-architecture)
mkdir -p "$lists"
cd "$fixes"
: > Packages
build pt-fix 1.1
build pt-only 1.1
build pt-break 1.1 "Conflicts: pt-rival"
build pt-pin 2.0
mv Packages "$lists/Packages"
(
  cd dists/stable-security
  file=main/binary-$(dpkg --print-architecture)/Packages
  {
    printf 'Origin: Test\nLabel: Test-Security\nSuite: stable-security\nCodename: test-security\n'
    printf 'Date: %s\n' "$(LC_ALL=C date -Ru)"
    printf 'Architectures: %s\nComponents: main\nSHA256:\n' "$(dpkg --print-architecture)"
    printf ' %s %s %s\n' "$(sha256sum < "$file" | cut -d ' ' -f 1)" "$(stat -c %s "$file")" "$file"
  } > Release
)

find /etc/apt/sources.list.d /var/lib/apt/lists -type f -delete
{
  echo "deb [trusted=yes] file:$repo ./"
  echo "deb [trusted=yes] file:$fixes stable-security main"
} > /etc/apt/sources.list
apt-get update
