# Создаёт в образе тестового сервера местный репозиторий APT с пакетом
# servmgrbox-demo версий 1.0 и 2.0 и ставит первую. Остальные источники
# убираются. Запускается только при сборке образа.
set -e
mkdir -p /srv/repo
cd /srv/repo
for version in 1.0 2.0; do
  mkdir -p /tmp/demo/DEBIAN
  cat > /tmp/demo/DEBIAN/control <<CONTROL
Package: servmgrbox-demo
Version: $version
Architecture: all
Maintainer: Test <test@example.com>
Description: Test package - with a dash
CONTROL
  dpkg-deb -b /tmp/demo "demo_$version.deb"
  {
    cat /tmp/demo/DEBIAN/control
    echo "Filename: ./demo_$version.deb"
    echo "Size: $(stat -c %s "demo_$version.deb")"
    echo "SHA256: $(sha256sum < "demo_$version.deb" | cut -d ' ' -f 1)"
    echo
  } >> Packages
done
rm -rf /tmp/demo /etc/apt/sources.list.d/* /var/lib/apt/lists/*
echo 'deb [trusted=yes] file:/srv/repo ./' > /etc/apt/sources.list
apt-get update
apt-get install -y servmgrbox-demo=1.0
