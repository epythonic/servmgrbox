# Сценарии очистки: cleanup_sizes.sh и cleanup_run.sh. Подключается в конце
# apt-scenarios.sh и apk-scenarios.sh, поэтому функции берёт из common.sh.
#
# Журнал здесь поддельный: вместо journalctl стоит программа, которая удаляет
# старый файл. С настоящим журналом скрипт проверяет живой тест cleanup::live_tests.

# clean BODY ARGUMENTS...: скрипт очистки, как его собирает приложение; ответ в
# /tmp/clean
clean() {
  cat "$S/package_common.sh" "$S/cleanup_common.sh" "$S/cleanup_$1.sh" > /tmp/clean.sh
  shift
  sh /tmp/clean.sh MM "$@" > /tmp/clean 2>/tmp/err
}
# answer: ответ очистки без размеров, через «;»
answer() { sed 's/^MM //; s/^\(before\|after\) [0-9][0-9]*$/\1 N/' /tmp/clean | paste -s -d ';' -; }
# size NAME: названный размер
size() { sed -n "s/^MM $1 //p" /tmp/clean; }

echo "C1. the journal"
rm -rf /var/log/journal /run/log/journal
clean sizes
expect "a server without a journal" "" "$(grep 'MM journal' /tmp/clean)"
expect "the answer is whole" "MM end" "$(tail -n 1 /tmp/clean)"
clean run journal 200
expect "nothing to clean" "refused absent" "$(answer)"
mkdir -p /var/log/journal/id
dd if=/dev/zero of=/var/log/journal/id/old bs=1024 count=3000 2>/dev/null
dd if=/dev/zero of=/var/log/journal/id/new bs=1024 count=1000 2>/dev/null
cat > /usr/bin/journalctl <<'FAKE'
#!/bin/sh
echo "$*" > /tmp/asked
[ ! -e /tmp/broken ] || { echo 'Failed to vacuum' >&2; exit 1; }
rm /var/log/journal/id/old
echo 'Vacuuming done'
FAKE
chmod 755 /usr/bin/journalctl
clean sizes
expect "its size" yes "$([ "$(section journal /tmp/clean)" -ge 4000 ] && echo yes)"
touch /tmp/broken; clean run journal 200
expect "a refusal is not a success" "before N;after N;code 1" "$(answer)"
expect "nothing is freed" "$(size before)" "$(size after)"
expect "the words of the program" "Failed to vacuum" "$(cat /tmp/err)"
rm /tmp/broken; clean run journal 200
expect "the journal is cleaned" "before N;after N;code 0" "$(answer)"
expect "the size is given, and the file being written is left alone" "--vacuum-size=200M" "$(cat /tmp/asked)"
expect "it is measured again" yes "$([ $(($(size before) - $(size after))) -ge 3000 ] && echo yes)"
expect "new records stay" yes "$([ -e /var/log/journal/id/new ] && echo yes)"
rm -rf /usr/bin/journalctl /var/log/journal
