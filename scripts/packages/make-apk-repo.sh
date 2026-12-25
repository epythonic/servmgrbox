# Создаёт два местных репозитория apk с теми же неудобными пакетами pt-*, что и
# make-apt-repo.sh: /srv/pt/old с версиями 1.0 и /srv/pt/new с 2.0. Остальные
# источники убираются. Запускается от root только при сборке образа: у
# сценариев scripts/test-packages.sh и у сервера sbx-alpine-fw. Нужен abuild.
#
# Подключён старый репозиторий; новый подключают дописыванием строки в
# /etc/apk/repositories.
set -e
abuild-keygen -a -n -q
# В новых версиях abuild хранит ключи не в ~/.abuild, а в ~/.config.
find /root -name '*.rsa.pub' -exec cp {} /etc/apk/keys/ \;

# build SET NAME VERSION [DEPENDS] [POST_INSTALL] [SETTINGS]: собрать пакет в
# репозиторий SET
build() {
  dir=/srv/build/$1/$2
  mkdir -p "$dir"
  {
    printf 'pkgname=%s\npkgver=%s\npkgrel=0\n' "$2" "$3"
    printf 'pkgdesc="Test package - with a dash"\nurl="https://example.com/%s"\n' "$2"
    printf 'arch="noarch"\nlicense="MIT"\noptions="!check !tracedeps"\ndepends="%s"\n' "$4"
    if [ -n "$5" ]; then printf 'install="%s.post-install"\n' "$2"; fi
    printf 'package() {\n  mkdir -p "$pkgdir/usr/share/%s"\n  echo %s > "$pkgdir/usr/share/%s/version"\n' "$2" "$3" "$2"
    if [ -n "$6" ]; then printf '  mkdir -p "$pkgdir/etc/%s"\n  echo "%s" > "$pkgdir/etc/%s/main.conf"\n' "$2" "$6" "$2"; fi
    printf '}\n'
  } > "$dir/APKBUILD"
  if [ -n "$5" ]; then printf '#!/bin/sh\nset -e\n%b\n' "$5" > "$dir/$2.post-install"; fi
  (cd "$dir" && abuild -F -d -q -P /srv/pt rootpkg index) >/tmp/abuild.log 2>&1 || { cat /tmp/abuild.log; exit 1; }
}

slow='for i in 1 2 3 4 5 6 7 8; do echo "step $i"; echo "$i" >> /var/log/pt-slow; sleep 1; done\necho finished >> /var/log/pt-slow'
build old pt-lib 1.0 "" "" "color=red"
build old pt-app 1.0 "pt-lib"
build old pt-grow 1.0
build old pt-held 1.0
build old pt-extra 1.0
build old pt-foe 1.0 "!pt-app"
build old pt-slow 1.0 "" "$slow"
build old pt-bad 1.0 "" '[ -e /etc/pt-allow ] || { echo "cannot start" >&2; exit 3; }'
build old pt-c++ 1.0
build old servmgrbox-demo 1.0
build new pt-lib 2.0 "" "" "color=blue"
build new pt-app 2.0 "pt-lib"
build new pt-grow 2.0 "pt-extra"
build new pt-held 2.0
build new servmgrbox-demo 2.0

rm -r /srv/build
echo /srv/pt/old > /etc/apk/repositories
apk update
