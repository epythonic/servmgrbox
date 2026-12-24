#!/bin/sh
# Сценарии для src-tauri/src/scripts/replace_file.sh. Выполняется от root в
# одноразовом контейнере, который запускает scripts/test-remote-writes.sh;
# /small — tmpfs на 64 КБ, чтобы намеренно исчерпать место на диске.

. /helpers/common.sh
. /helpers/race.sh
S=/scripts/replace_file.sh

echo "1. root replaces a file owned by someone else, mode 640"
d=$W/s1; mkdir $d; echo old >$d/conf; chown owner1:shared $d/conf; chmod 640 $d/conf
stage $d; fill new
before=$(stat -c '%U:%G:%a' $d/conf)
out=$(sh $S $d/conf $up "$(sum $d/conf)" "sha256:$(sum $upload)" auto); rc=$?
expect "exit status" 0 $rc
expect "atomic replace" replaced "$out"
expect "content" new "$(cat $d/conf)"
expect "owner, group, mode" "$before" "$(stat -c '%U:%G:%a' $d/conf)"
expect "no leftovers" 0 "$(leftovers $d)"

echo "2. deploy1 edits owner1's file through the group"
d=$W/s2; mkdir $d; chown deploy1:shared $d; chmod 775 $d
echo old >$d/page; chown owner1:shared $d/page; chmod 664 $d/page
stage $d deploy1; fill new deploy1
out=$(as deploy1 "sh $S $d/page $up any size:4 auto"); rc=$?
expect "exit status" 0 $rc
expect "written in place" inplace "$out"
expect "content" new "$(cat $d/page)"
expect "owner kept" "owner1:shared:664" "$(stat -c '%U:%G:%a' $d/page)"
expect "no leftovers" 0 "$(leftovers $d)"

echo "3. hard link stays a hard link"
d=$W/s3; mkdir $d; echo old >$d/a; ln $d/a $d/b; stage $d; fill new
out=$(sh $S $d/a $up any size:4 auto); rc=$?
expect "exit status" 0 $rc
expect "written in place" inplace "$out"
expect "second name sees new content" new "$(cat $d/b)"
expect "link count" 2 "$(stat -c %h $d/a)"
expect "no leftovers" 0 "$(leftovers $d)"

echo "4. file changed on the server before the replace"
d=$W/s4; mkdir $d; echo old >$d/f; opened=$(sum $d/f); echo theirs >$d/f; stage $d; fill mine
out=$(sh $S $d/f $up "$opened" size:5 auto); rc=$?
expect "exit status" 10 $rc
expect "reports the current checksum" "$(sum $d/f)" "$out"
expect "their content kept" theirs "$(cat $d/f)"
expect "upload removed" 0 "$(leftovers $d)"

echo "5. file deleted on the server before the replace"
d=$W/s5; mkdir $d; stage $d; fill mine
out=$(sh $S $d/f $up 0000 size:5 auto); rc=$?
expect "exit status" 10 $rc
expect "says missing" missing "$out"
expect "file not created" no "$([ -e $d/f ] && echo yes || echo no)"
expect "no leftovers" 0 "$(leftovers $d)"

echo "6. upload cut short"
d=$W/s6; mkdir $d; echo old >$d/f; stage $d; fill ne
sh $S $d/f $up any size:4 auto >/dev/null 2>&1; rc=$?
expect "exit status" 12 $rc
expect "content kept" old "$(cat $d/f)"
expect "upload removed" 0 "$(leftovers $d)"

echo "7. disk fills up while writing in place"
d=/small/s7; mkdir $d; bytes 12000 o >$d/f; ln $d/f $d/g; chmod 600 $d/f; old=$(sum $d/f)
stage $d; bytes 20000 n >$upload; chmod 600 $upload
bytes 16000 x >$d/filler
out=$(sh $S $d/f $up "$old" size:20000 auto 2>/dev/null); rc=$?
expect "exit status" 14 $rc
expect "old content restored" "$old" "$(sum $d/f)"
expect "backup path reported" "$up/backup.servmgrbox" "$out"
expect "backup holds the old content" "$old" "$(sum "$out" 2>/dev/null)"
expect "backup is private" 600 "$(stat -c %a "$out" 2>/dev/null)"
expect "upload removed" no "$([ -e $upload ] && echo yes || echo no)"
rm -rf $d

echo "8. no room for the backup copy"
d=/small/s8; mkdir $d; bytes 12000 o >$d/f; ln $d/f $d/g; old=$(sum $d/f)
stage $d; bytes 20000 n >$upload; bytes 24000 x >$d/filler
sh $S $d/f $up "$old" size:20000 auto >/dev/null 2>&1; rc=$?
expect "exit status" 13 $rc
expect "content kept" "$old" "$(sum $d/f)"
expect "no leftovers" 0 "$(leftovers $d)"
rm -rf $d

echo "9. sha256sum is not installed"
d=$W/s9; mkdir $d; echo old >$d/f; stage $d; fill new
mkdir /nosha
for tool in sh stat mv cp cat chmod chown rm rmdir ls id ln; do ln -s "$(command -v $tool)" /nosha/$tool; done
err=$(PATH=/nosha sh $S $d/f $up any size:4 auto 2>&1 >/dev/null); rc=$?
expect "exit status" 11 $rc
expect "names the program" "The server has no sha256sum command" "$err"
expect "content kept" old "$(cat $d/f)"
expect "no leftovers" 0 "$(leftovers $d)"

echo "10. private file stays private"
d=$W/s10; mkdir $d; echo secret >$d/key; chown owner1 $d/key; chmod 600 $d/key
stage $d; fill secret2
expect "upload unreadable to others" denied "$(as deploy1 "cat $upload" >/dev/null 2>&1 && echo readable || echo denied)"
sh $S $d/key $up any size:8 auto >/dev/null; rc=$?
expect "exit status" 0 $rc
expect "owner and mode" "owner1:600" "$(stat -c '%U:%a' $d/key)"

echo "11. a symbolic link is refused"
d=$W/s11; mkdir $d; echo old >$d/real; ln -s real $d/link; stage $d; fill new
sh $S $d/link $up any size:4 auto >/dev/null 2>&1; rc=$?
expect "exit status" 16 $rc
expect "still a link" yes "$([ -L $d/link ] && echo yes || echo no)"
expect "content kept" old "$(cat $d/real)"
expect "no leftovers" 0 "$(leftovers $d)"

echo "12. upload stored outside the target directory"
d=$W/s12; mkdir $d $d/elsewhere; echo old >$d/f; chown owner1:shared $d/f; chmod 640 $d/f; stage $d/elsewhere; fill new
out=$(sh $S $d/f $up any size:4 inplace); rc=$?
expect "exit status" 0 $rc
expect "written in place" inplace "$out"
expect "owner, group, mode" "owner1:shared:640" "$(stat -c '%U:%G:%a' $d/f)"
expect "no leftovers" 0 "$(leftovers $d/elsewhere)"

echo "13. script cut short does nothing"
d=$W/s13; mkdir $d; echo old >$d/f; stage $d; fill new
head -c 6000 $S | sh -s -- $d/f $up any size:4 auto >/dev/null 2>&1; rc=$?
expect "fails" yes "$([ $rc -ne 0 ] && echo yes || echo no)"
expect "content kept" old "$(cat $d/f)"

echo "14. file with an ACL keeps it"
d=$W/s14; mkdir $d; echo old >$d/f
if command -v setfacl >/dev/null 2>&1 && setfacl -m u:deploy1:rw $d/f 2>/dev/null; then
  stage $d; fill new
  out=$(sh $S $d/f $up any size:4 auto); rc=$?
  expect "exit status" 0 $rc
  expect "written in place" inplace "$out"
  expect "ACL kept" 1 "$(getfacl -p $d/f 2>/dev/null | grep -c '^user:deploy1:rw-')"
else
  echo "  skip  setfacl is not available here"
fi

echo "15. the upload directory is not private"
d=$W/s15; mkdir $d; echo old >$d/f; stage $d; fill new; chmod 755 $up
sh $S $d/f $up any size:4 auto >/dev/null 2>&1; rc=$?
expect "exit status" 12 $rc
expect "content kept" old "$(cat $d/f)"

echo "16. root saves in another user's directory; the directory owner swaps the upload directory before the script starts"
d=$W/s16; mkdir $d; chown owner1 $d; echo old >$d/conf; chown owner1:shared $d/conf; chmod 640 $d/conf
echo rootsecret >$W/victim16; chmod 600 $W/victim16
stage $d; fill new
as owner1 "mv $up $d/aside && mkdir -m 700 $up && ln -s $W/victim16 $up/upload.servmgrbox"
sh $S $d/conf $up any size:4 auto >/dev/null 2>&1; rc=$?
expect "exit status" 12 $rc
expect "victim owner and mode" "root:root:600" "$(stat -c '%U:%G:%a' $W/victim16)"
expect "victim content" rootsecret "$(cat $W/victim16)"
expect "target kept" old "$(cat $d/conf)"

echo "17. the same swap in the middle of the script, right before chown"
d=$W/s17; mkdir $d; chown owner1 $d; echo old >$d/conf; chown owner1:shared $d/conf; chmod 640 $d/conf
echo rootsecret >$W/victim17; chmod 600 $W/victim17
stage $d; fill new
race_before chown 1 "su owner1 -s /bin/sh -c 'mv $up $d/aside && mkdir -m 700 $up && ln -s $W/victim17 $up/upload.servmgrbox'"
out=$(PATH=$RACE_BIN:$PATH sh $S $d/conf $up any size:4 auto 2>/dev/null); rc=$?
expect "the swap happened" yes "$(race_fired && echo yes || echo no)"
expect "victim owner and mode" "root:root:600" "$(stat -c '%U:%G:%a' $W/victim17)"
expect "victim content" rootsecret "$(cat $W/victim17)"
expect "exit status" 0 $rc
expect "target written" new "$(cat $d/conf)"
expect "target owner, group, mode" "owner1:shared:640" "$(stat -c '%U:%G:%a' $d/conf)"
race_reset

echo "18. writing in place; the directory owner swaps the target for a link right before the write"
d=$W/s18; mkdir $d; chown owner1 $d; echo old >$d/f; ln $d/f $d/g
echo rootdata >$W/victim18; chmod 600 $W/victim18
stage $d; fill new
race_before cp 1 "su owner1 -s /bin/sh -c 'rm -f $d/f && ln -s $W/victim18 $d/f'"
out=$(PATH=$RACE_BIN:$PATH sh $S $d/f $up any size:4 auto 2>/dev/null); rc=$?
expect "the swap happened" yes "$(race_fired && echo yes || echo no)"
expect "victim content" rootdata "$(cat $W/victim18)"
expect "victim owner and mode" "root:root:600" "$(stat -c '%U:%G:%a' $W/victim18)"
expect "the opened file got the content" new "$(cat $d/g)"
race_reset

echo "19. deploy1 saves in a group-writable directory; a group member swaps the upload directory right before chmod"
d=$W/s19; mkdir $d; chown owner1:shared $d; chmod 775 $d
as deploy1 "echo key >/home/deploy1/private; chmod 400 /home/deploy1/private; echo old >$d/page; chmod 664 $d/page"
chmod 711 /home/deploy1
stage $d deploy1; fill new deploy1
# Обёртка выполняется от deploy1, поэтому подмену делает он же: участник
# группы с правом записи в каталог может сделать то же самое.
race_before chmod 1 "mv $up $d/aside && mkdir -m 700 $up && ln -s /home/deploy1/private $up/upload.servmgrbox"
as deploy1 "PATH=$RACE_BIN:\$PATH sh $S $d/page $up any size:4 auto" >/dev/null 2>&1; rc=$?
expect "the swap happened" yes "$(race_fired && echo yes || echo no)"
expect "private file mode" "deploy1:400" "$(stat -c '%U:%a' /home/deploy1/private)"
expect "exit status" 0 $rc
expect "target written" new "$(cat $d/page)"
race_reset

echo "20. directory with a default ACL does not widen access"
d=$W/s20; mkdir $d
if command -v setfacl >/dev/null 2>&1 && setfacl -d -m u:deploy1:rx $d 2>/dev/null; then
  (umask 077; echo old >$d/secret); setfacl -b $d/secret; chmod 640 $d/secret
  expect "unreadable before" denied "$(as deploy1 "cat $d/secret" >/dev/null 2>&1 && echo readable || echo denied)"
  stage $d; fill new
  out=$(sh $S $d/secret $up any size:4 auto); rc=$?
  expect "exit status" 0 $rc
  expect "content" new "$(cat $d/secret)"
  expect "unreadable after" denied "$(as deploy1 "cat $d/secret" >/dev/null 2>&1 && echo readable || echo denied)"
  expect "mode" 640 "$(stat -c %a $d/secret)"
  expect "no ACL appeared" 0 "$(getfacl -sp $d/secret 2>/dev/null | grep -c .)"
  expect "no leftovers" 0 "$(leftovers $d)"
else
  echo "  skip  setfacl is not available here"
fi

echo "21. without getfacl the file is still replaced whole"
d=$W/s21; mkdir $d; echo old >$d/f; stage $d; fill new
mkdir /nofacl
for tool in sh sha256sum stat mv cp cat chmod chown rm rmdir ls id ln; do ln -s "$(command -v $tool)" /nofacl/$tool; done
out=$(PATH=/nofacl sh $S $d/f $up any size:4 auto); rc=$?
expect "exit status" 0 $rc
expect "atomic replace" replaced "$out"

echo "22. the owner saves a setgid file: the bit survives both ways"
d=$W/s22; mkdir $d; chown owner1:shared $d
as owner1 "echo old >$d/tool; chgrp shared $d/tool; chmod 2775 $d/tool"
stage $d owner1; fill new owner1
out=$(as owner1 "sh $S $d/tool $up any size:4 auto"); rc=$?
expect "exit status" 0 $rc
expect "mode after a replace" 2775 "$(stat -c %a $d/tool)"
as owner1 "ln $d/tool $d/tool2"
stage $d owner1; fill newer owner1
out=$(as owner1 "sh $S $d/tool $up any size:6 auto"); rc=$?
expect "exit status" 0 $rc
expect "written in place" inplace "$out"
expect "content" newer "$(cat $d/tool)"
expect "mode after writing in place" 2775 "$(stat -c %a $d/tool)"

echo "23. a group member cannot keep someone else's setgid bit, so nothing is written"
d=$W/s23; mkdir $d; chown owner1:shared $d; chmod 755 $d
echo old >$d/tool; chown owner1:shared $d/tool; chmod 2775 $d/tool
mkdir $W/up23; chmod 777 $W/up23; stage $W/up23 deploy1; fill new deploy1
err=$(as deploy1 "sh $S $d/tool $up any size:4 inplace" 2>&1 >/dev/null); rc=$?
expect "exit status" 16 $rc
expect "explains why" yes "$(printf '%s' "$err" | grep -q 'setuid or setgid' && echo yes || echo no)"
expect "content kept" old "$(cat $d/tool)"
expect "mode kept" 2775 "$(stat -c %a $d/tool)"
expect "no leftovers" 0 "$(leftovers $W/up23)"

echo "24. a file with capabilities is not written"
d=$W/s24; mkdir $d; echo old >$d/bin
if command -v setcap >/dev/null 2>&1 && setcap cap_net_bind_service+ep $d/bin 2>/dev/null; then
  stage $d; fill new
  err=$(sh $S $d/bin $up any size:4 auto 2>&1 >/dev/null); rc=$?
  expect "exit status" 16 $rc
  expect "explains why" yes "$(printf '%s' "$err" | grep -q 'capabilities' && echo yes || echo no)"
  expect "content kept" old "$(cat $d/bin)"
  expect "capabilities kept" 1 "$(getcap $d/bin | grep -c cap_net_bind_service)"
else
  echo "  skip  setcap is not available here"
fi

echo "25. the script is terminated in the middle of writing in place"
d=$W/s25; mkdir $d; bytes 3000000 o >$d/f; ln $d/f $d/g; old=$(sum $d/f)
stage $d; bytes 3000000 n >$upload; chmod 600 $upload
mkdir /term; real_cat=$(command -v cat)
cat >/term/cat <<WRAPPER
#!/bin/sh
# Пишет треть файла и завершает скрипт сигналом, как это сделал бы сервер.
case "\$1" in
  *upload.servmgrbox) head -c 1000000 "\$1"; kill -TERM \$PPID; sleep 1; exit 1 ;;
esac
exec $real_cat "\$@"
WRAPPER
chmod 755 /term/cat
out=$(PATH=/term:$PATH sh $S $d/f $up any size:3000000 auto 2>/dev/null); rc=$?
expect "exit status" 14 $rc
expect "old content back" "$old" "$(sum $d/f)"
expect "backup path reported" "$up/backup.servmgrbox" "$out"
expect "backup holds the old content" "$old" "$(sum "$up/backup.servmgrbox" 2>/dev/null)"

echo "26. a new file is created with the permissions it was given"
d=$W/s26; mkdir $d; stage $d; fill new
out=$(sh $S $d/fresh $up absent size:4 auto 640); rc=$?
expect "exit status" 0 $rc
expect "says created" replaced "$out"
expect "content" new "$(cat $d/fresh)"
expect "mode" 640 "$(stat -c %a $d/fresh)"
expect "one name only" 1 "$(stat -c %h $d/fresh)"
expect "no leftovers" 0 "$(leftovers $d)"

echo "27. creating never replaces a file that is already there"
d=$W/s27; mkdir $d; echo theirs >$d/taken; stage $d; fill mine
out=$(sh $S $d/taken $up absent size:5 auto 644); rc=$?
expect "exit status" 10 $rc
expect "says exists" exists "$out"
expect "their content kept" theirs "$(cat $d/taken)"
expect "no leftovers" 0 "$(leftovers $d)"

echo "28. a file that appears at the last moment is not replaced either"
d=$W/s28; mkdir $d; stage $d; fill mine
race_before ln 1 "echo theirs >$d/late"
out=$(PATH=$RACE_BIN:$PATH sh $S $d/late $up absent size:5 auto 644); rc=$?
expect "the file appeared" yes "$(race_fired && echo yes || echo no)"
expect "exit status" 10 $rc
expect "says exists" exists "$out"
expect "their content kept" theirs "$(cat $d/late)"
race_reset

echo "29. a dangling link where the new file should go is not followed"
d=$W/s29; mkdir $d; ln -s $W/s29-elsewhere $d/name; stage $d; fill mine
out=$(sh $S $d/name $up absent size:5 auto 644); rc=$?
expect "exit status" 10 $rc
expect "nothing created through the link" no "$([ -e $W/s29-elsewhere ] && echo yes || echo no)"

echo "30. root creates a file in another user's directory; the owner swaps the upload for a link"
d=$W/s30; mkdir $d; chown owner1 $d
echo rootsecret >$W/victim30; chmod 600 $W/victim30
stage $d; fill new
as owner1 "mv $up $d/aside && mkdir -m 700 $up && ln -s $W/victim30 $up/upload.servmgrbox"
sh $S $d/fresh $up absent size:4 auto 644 >/dev/null 2>&1; rc=$?
expect "exit status" 12 $rc
expect "victim mode" "root:600" "$(stat -c '%U:%a' $W/victim30)"
expect "nothing created" no "$([ -e $d/fresh ] && echo yes || echo no)"
stage $d; fill new
race_before chmod 1 "su owner1 -s /bin/sh -c 'mv $up $d/aside2 && mkdir -m 700 $up && ln -s $W/victim30 $up/upload.servmgrbox'"
out=$(PATH=$RACE_BIN:$PATH sh $S $d/fresh $up absent size:4 auto 644 2>/dev/null); rc=$?
expect "the swap happened" yes "$(race_fired && echo yes || echo no)"
expect "victim mode after the late swap" "root:600" "$(stat -c '%U:%a' $W/victim30)"
expect "the file was created with its own permissions" "root:644" "$(stat -c '%U:%a' $d/fresh 2>/dev/null)"
race_reset

echo "31. a new file in a setgid directory gets the directory's group"
d=$W/s31; mkdir $d; chown owner1:shared $d; chmod 2775 $d
stage $d deploy1; fill new deploy1
expect "the upload directory inherited setgid" 2700 "$(stat -c %a $up)"
out=$(as deploy1 "sh $S $d/page $up absent size:4 auto 640"); rc=$?
expect "exit status" 0 $rc
expect "owner, group, mode" "deploy1:shared:640" "$(stat -c '%U:%G:%a' $d/page)"
expect "no leftovers" 0 "$(leftovers $d)"

echo "32. a file that vanished is created again with the given permissions"
d=$W/s32; mkdir $d; stage $d; fill new
out=$(sh $S $d/gone $up any size:4 auto 600); rc=$?
expect "exit status" 0 $rc
expect "mode" 600 "$(stat -c %a $d/gone)"

echo "33. a new file is created by copying when the upload cannot sit next to it"
d=$W/s33; mkdir $d $W/home33; stage $W/home33; fill new
out=$(sh $S $d/fresh $up absent size:4 inplace 640); rc=$?
expect "exit status" 0 $rc
expect "content" new "$(cat $d/fresh)"
expect "mode" 640 "$(stat -c %a $d/fresh)"
expect "no leftovers" 0 "$(leftovers $W/home33)"
stage $W/home33; fill mine
out=$(sh $S $d/fresh $up absent size:5 inplace 644); rc=$?
expect "an existing file is not replaced" "10 exists" "$rc $out"
expect "its content is kept" new "$(cat $d/fresh)"
ln -s $W/s33-elsewhere $d/dangling; stage $W/home33; fill mine
out=$(sh $S $d/dangling $up absent size:5 inplace 644); rc=$?
expect "a dangling link is not followed" "10 no" "$rc $([ -e $W/s33-elsewhere ] && echo yes || echo no)"

echo "34. an upload that may replace creates a missing file by copying too"
d=$W/s34; mkdir $d $W/home34; stage $W/home34; fill new
out=$(sh $S $d/fresh $up any size:4 inplace 640); rc=$?
expect "exit status and answer" "0 replaced" "$rc $out"
expect "content" new "$(cat $d/fresh)"
expect "mode" 640 "$(stat -c %a $d/fresh)"
expect "no leftovers" 0 "$(leftovers $W/home34)"

exit $failed
