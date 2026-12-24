#!/bin/sh
# Сценарии для replace_crontab.sh и cron_listing.sh из src-tauri/src/scripts/.
# Выполняется от root
# в одноразовом контейнере, который запускает scripts/test-remote-writes.sh,
# с тем crontab, что есть в образе: BusyBox в Alpine, Vixie cron в Debian.

S=/scripts/replace_crontab.sh
failed=0
W=/work
mkdir -p "$W"

sum() { sha256sum <"$1" | { read -r h _; printf '%s' "$h"; }; }
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s: %s\n' "$1" "$2"; failed=1; }
expect() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "wanted [$2], got [$3]"; fi; }
leftovers() { ls -A "$W" | grep -c servmgrbox; }
listed() { crontab -l 2>/dev/null >$W/listed; sum $W/listed; }
# upload NAME CONTENT: подготовить новый crontab так же, как приложение
upload() { (umask 077; printf '%s' "$2" >"$W/.servmgrbox-$1.tmp"); }
install() { sh $S "$W/.servmgrbox-$1.tmp" "$2" "sha256:$(sum "$W/.servmgrbox-$1.tmp")"; }

crontab -r 2>/dev/null

echo "1. first crontab for a user who has none"
upload 1 '0 1 * * * /backup
'
out=$(install 1 absent); rc=$?
expect "exit status" 0 $rc
expect "says written" written "$out"
expect "installed" "0 1 * * * /backup" "$(crontab -l)"
expect "no leftovers" 0 "$(leftovers)"

echo "2. replace the crontab that was read"
before=$(listed)
upload 2 '# note
0 2 * * * echo "a   b"
'
out=$(install 2 "$before"); rc=$?
expect "exit status" 0 $rc
expect "inner spaces kept" '0 2 * * * echo "a   b"' "$(crontab -l | tail -1)"
expect "no leftovers" 0 "$(leftovers)"

echo "3. crontab changed between reading and writing"
before=$(listed)
printf '%s\n' '0 3 * * * /theirs' | crontab -
upload 3 '0 4 * * * /mine
'
install 3 "$before" >/dev/null 2>&1; rc=$?
expect "exit status" 10 $rc
expect "their crontab kept" "0 3 * * * /theirs" "$(crontab -l)"
expect "no leftovers" 0 "$(leftovers)"

echo "4. a crontab appeared where none was expected"
upload 4 '0 4 * * * /mine
'
install 4 absent >/dev/null 2>&1; rc=$?
expect "exit status" 10 $rc
expect "their crontab kept" "0 3 * * * /theirs" "$(crontab -l)"

echo "5. the crontab was removed after it was read"
before=$(listed); crontab -r
upload 5 '0 4 * * * /mine
'
install 5 "$before" >/dev/null 2>&1; rc=$?
expect "exit status" 10 $rc
expect "still no crontab" no "$(crontab -l >/dev/null 2>&1 && echo yes || echo no)"
expect "no leftovers" 0 "$(leftovers)"

echo "6. reading the crontab fails for another reason"
printf '%s\n' '0 5 * * * /keep' | crontab -
mkdir -p /fake
for t in sha256sum cat rm sh; do ln -sf "$(command -v $t)" /fake/$t; done
cat >/fake/crontab <<'F'
#!/bin/sh
echo "crontab: the spool is locked" >&2
exit 1
F
chmod +x /fake/crontab
upload 6 '0 6 * * * /mine
'
err=$(PATH=/fake sh $S "$W/.servmgrbox-6.tmp" absent "sha256:$(sum "$W/.servmgrbox-6.tmp")" 2>&1 >/dev/null); rc=$?
expect "exit status" 16 $rc
expect "shows the server's reply" "crontab: the spool is locked" "$err"
expect "crontab kept" "0 5 * * * /keep" "$(crontab -l)"
expect "no leftovers" 0 "$(leftovers)"

echo "7. the server rejects the new crontab"
before=$(listed)
upload 7 'this is not a crontab line
'
install 7 "$before" >/dev/null 2>&1; rc=$?
if [ $rc -eq 0 ]; then
  echo "  skip  this crontab accepts anything (BusyBox does not validate)"
  printf '%s\n' '0 5 * * * /keep' | crontab -
else
  expect "exit status" 16 $rc
  expect "crontab kept" "0 5 * * * /keep" "$(crontab -l)"
  expect "no leftovers" 0 "$(leftovers)"
fi

echo "8. an install that fails after damaging the crontab is rolled back"
real=$(command -v crontab)
cat >/fake/crontab <<F
#!/bin/sh
# Выводит и восстанавливает как настоящий, но при новой установке стирает
# crontab и сообщает об ошибке.
case "\$1" in
  -l|-r) exec $real "\$@" ;;
  *.cur) exec $real "\$@" ;;
  *) $real -r; echo "crontab: write failed" >&2; exit 1 ;;
esac
F
before=$(listed)
upload 8 '0 8 * * * /mine
'
PATH=/fake sh $S "$W/.servmgrbox-8.tmp" "$before" "sha256:$(sum "$W/.servmgrbox-8.tmp")" >/dev/null 2>&1; rc=$?
expect "exit status" 14 $rc
expect "previous crontab back" "0 5 * * * /keep" "$(crontab -l)"
expect "no leftovers" 0 "$(leftovers)"

echo "9. upload cut short"
before=$(listed)
upload 9 '0 9 * * * /mi'
sh $S "$W/.servmgrbox-9.tmp" "$before" "sha256:0000" >/dev/null 2>&1; rc=$?
expect "exit status" 12 $rc
expect "crontab kept" "0 5 * * * /keep" "$(crontab -l)"
expect "no leftovers" 0 "$(leftovers)"

echo "10. a required program is missing"
upload 10 'x
'
mkdir /nosha
for tool in sh crontab cat rm; do ln -s "$(command -v $tool)" /nosha/$tool; done
PATH=/nosha sh $S "$W/.servmgrbox-10.tmp" absent sha256:0 >/dev/null 2>&1; rc=$?
expect "no leftovers" 0 "$(leftovers)"
expect "exit status" 11 $rc
rm -f "$W/.servmgrbox-10.tmp"

echo "11. script cut short does nothing"
upload 11 '0 11 * * * /mine
'
head -c 2600 $S | sh -s -- "$W/.servmgrbox-11.tmp" "$before" "sha256:$(sum "$W/.servmgrbox-11.tmp")" >/dev/null 2>&1; rc=$?
expect "fails" yes "$([ $rc -ne 0 ] && echo yes || echo no)"
expect "crontab kept" "0 5 * * * /keep" "$(crontab -l)"

echo "12. clock, cron program and system files"
L=/scripts/cron_listing.sh
# part NAME: строки одной части ответа
part() { P="M $1" awk 'index($0, "M ") == 1 { on = ($0 == ENVIRON["P"]); next } on' $W/listing; }
# facts PATH: что скрипт отметил у файла
facts() { P=$1 awk 'index($0, "M file ") == 1 { path = $0; sub(/^M file [0-9]+ [^ ]+ /, "", path); if (path == ENVIRON["P"]) print $4 }' $W/listing; }
if [ -e /etc/crontab ] || [ -d /etc/cron.d ]; then rm -r /etc/crontab /etc/cron.d 2>/dev/null; fi
mkdir -p /etc/cron.d/folder
printf '# note\n\n1 2 * * * root /a   b\nM daemon\n' >/etc/crontab
printf '3 4 * * * root /c' >'/etc/cron.d/odd\name x'
sh $L M files >$W/listing; rc=$?
expect "exit status" 0 $rc
expect "clock with an offset" 1 "$(part clock | grep -Ec '^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:]{8}[+-][0-9]{4}$')"
if [ -e /etc/alpine-release ]; then program=busybox; else program=debian; fi
expect "cron program" $program "$(part program)"
expect "cron does not run" absent "$(sed -n '/^M daemon$/{n;p;q;}' $W/listing)"
expect "lines of a file as they are" '3 4 * * * root /c' "$(part 'file 2 nonewline /etc/cron.d/odd\name x')"
expect "a folder is not a file" 0 "$(grep -c folder $W/listing)"
expect "without files only the program" "M clock M program" "$(sh $L M | grep '^M' | paste -s -d ' ' -)"
sh $L another files >$W/other
expect "the mark is the caller's" 1 "$(grep -c '^another file 1 - /etc/crontab$' $W/other)"

echo "13. what makes cron distrust a file"
rm -r /etc/crontab /etc/cron.d
mkdir /etc/cron.d
f() { echo '* * * * * root /x' >"/etc/cron.d/$1"; chmod "${2:-644}" "/etc/cron.d/$1"; }
f plain; f group 664; f other 646; f exec 755; f owner; chown 1000 /etc/cron.d/owner
f hard; ln /etc/cron.d/hard $W/hard; f empty; : >/etc/cron.d/empty
echo '* * * * * root /x' >$W/target; ln -s $W/target /etc/cron.d/link
ln -s $W/target /etc/cron.d/theirs; chown -h 1000 /etc/cron.d/theirs
f long; awk 'BEGIN { for (i = 0; i < 20000; i++) print "# 0123456789012" }' >>/etc/cron.d/long
sh $L M files >$W/listing
printf '* * * * * root /x\r\n \r\n* * * * * root /y\n' >/etc/cron.d/windows
printf 'A=b\r\n* * * * * root /x\r\n' >/etc/cron.d/crlf
sh $L M files >$W/listing
for want in windows:cr2 crlf:- plain:- group:writable other:writable exec:exec owner:owner,linkowner hard:links empty:- link:- theirs:linkowner long:cut; do
  expect "${want%%:*}" "${want#*:}" "$(facts "/etc/cron.d/${want%%:*}")"
done
printf '@daily nosuchuser /x\n* * * * * root /y\n# * * * * * noone /z\n* * * * * -u /q\n' >/etc/cron.d/users
sh $L M files >$W/listing
expect "only the missing user is named" nosuchuser "$(part missing)"
chmod 600 /etc/cron.d/plain; chmod 755 $W; cp $L $W/listing.sh; chmod 644 $W/listing.sh
if command -v setpriv >/dev/null && setpriv --version 2>&1 | grep -q util-linux; then as="setpriv --reuid 1000 --regid 1000 --clear-groups"; else adduser -D reader 2>/dev/null; as="su reader -s /bin/sh -c"; fi
case $as in
  su*) $as "sh $W/listing.sh M files" >$W/seen 2>/dev/null ;;
  *) $as sh $W/listing.sh M files >$W/seen 2>/dev/null ;;
esac
expect "an unreadable file is named" 1 "$(grep -c '^M unread /etc/cron.d/plain$' $W/seen)"
chmod 700 /etc/cron.d
case $as in
  su*) $as "sh $W/listing.sh M files" >$W/seen 2>/dev/null ;;
  *) $as sh $W/listing.sh M files >$W/seen 2>/dev/null ;;
esac
expect "a closed folder is named" "M unread /etc/cron.d" "$(grep unread $W/seen)"
rm $W/hard $W/target
rm -r /etc/cron.d

echo "14. whether cron runs"
if [ -e /etc/alpine-release ]; then crond; else cron; fi
sleep 1
sh $L M files >$W/listing
expect "cron runs" running "$(part daemon)"
expect "no files at all" 0 "$(grep -c '^M file' $W/listing)"
expect "the crontab is kept" "0 5 * * * /keep" "$(crontab -l)"
PATH=/nosha sh $L M files >$W/listing 2>/dev/null; rc=$?
expect "missing programs do not stop it" 0 $rc

exit $failed
