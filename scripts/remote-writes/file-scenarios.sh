#!/bin/sh
# Сценарии для src-tauri/src/scripts/replace_file.sh. Выполняется от root в
# одноразовом контейнере, который запускает scripts/test-remote-writes.sh;
# /small — tmpfs на 64 КБ, чтобы намеренно исчерпать место на диске.

S=/scripts/replace_file.sh
failed=0
W=/work
mkdir -p "$W" && chmod 755 "$W"

if command -v useradd >/dev/null 2>&1; then
  groupadd shared && useradd -m owner1 && useradd -m deploy1 && usermod -aG shared deploy1 && usermod -aG shared owner1
else
  addgroup shared && adduser -D owner1 && adduser -D deploy1 && addgroup deploy1 shared && addgroup owner1 shared
fi >/dev/null 2>&1 || { echo "could not create test users"; exit 1; }

sum() { sha256sum <"$1" | { read -r h _; printf '%s' "$h"; }; }
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s: %s\n' "$1" "$2"; failed=1; }
# expect NAME WANTED ACTUAL: сравнить ожидаемое с полученным
expect() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "wanted [$2], got [$3]"; fi; }
bytes() { head -c "$1" /dev/zero | tr '\0' "$2"; }
leftovers() { ls -A "$1" | grep -c servmgrbox; }

echo "1. root replaces a file owned by someone else, mode 640"
d=$W/s1; mkdir $d; echo old >$d/conf; chown owner1:shared $d/conf; chmod 640 $d/conf
echo new >$d/.conf.servmgrbox-1.tmp; chmod 600 $d/.conf.servmgrbox-1.tmp
before=$(stat -c '%U:%G:%a' $d/conf)
out=$(sh $S $d/conf $d/.conf.servmgrbox-1.tmp "$(sum $d/conf)" "sha256:$(sum $d/.conf.servmgrbox-1.tmp)" auto); rc=$?
expect "exit status" 0 $rc
expect "atomic replace" replaced "$out"
expect "content" new "$(cat $d/conf)"
expect "owner, group, mode" "$before" "$(stat -c '%U:%G:%a' $d/conf)"
expect "no leftovers" 0 "$(leftovers $d)"

echo "2. deploy1 edits owner1's file through the group"
d=$W/s2; mkdir $d; chown deploy1:shared $d; chmod 775 $d
echo old >$d/page; chown owner1:shared $d/page; chmod 664 $d/page
su deploy1 -s /bin/sh -c "umask 077; echo new >$d/.page.servmgrbox-2.tmp"
out=$(su deploy1 -s /bin/sh -c "sh $S $d/page $d/.page.servmgrbox-2.tmp any size:4 auto"); rc=$?
expect "exit status" 0 $rc
expect "written in place" inplace "$out"
expect "content" new "$(cat $d/page)"
expect "owner kept" "owner1:shared:664" "$(stat -c '%U:%G:%a' $d/page)"
expect "no leftovers" 0 "$(leftovers $d)"

echo "3. hard link stays a hard link"
d=$W/s3; mkdir $d; echo old >$d/a; ln $d/a $d/b; echo new >$d/.a.servmgrbox-3.tmp
out=$(sh $S $d/a $d/.a.servmgrbox-3.tmp any size:4 auto); rc=$?
expect "exit status" 0 $rc
expect "written in place" inplace "$out"
expect "second name sees new content" new "$(cat $d/b)"
expect "link count" 2 "$(stat -c %h $d/a)"

echo "4. file changed on the server before the replace"
d=$W/s4; mkdir $d; echo old >$d/f; opened=$(sum $d/f); echo theirs >$d/f; echo mine >$d/.f.servmgrbox-4.tmp
out=$(sh $S $d/f $d/.f.servmgrbox-4.tmp "$opened" size:5 auto); rc=$?
expect "exit status" 10 $rc
expect "reports the current checksum" "$(sum $d/f)" "$out"
expect "their content kept" theirs "$(cat $d/f)"
expect "upload removed" 0 "$(leftovers $d)"

echo "5. file deleted on the server before the replace"
d=$W/s5; mkdir $d; echo mine >$d/.f.servmgrbox-5.tmp
out=$(sh $S $d/f $d/.f.servmgrbox-5.tmp 0000 size:5 auto); rc=$?
expect "exit status" 10 $rc
expect "says missing" missing "$out"
expect "file not created" no "$([ -e $d/f ] && echo yes || echo no)"

echo "6. upload cut short"
d=$W/s6; mkdir $d; echo old >$d/f; echo ne >$d/.f.servmgrbox-6.tmp
sh $S $d/f $d/.f.servmgrbox-6.tmp any size:4 auto >/dev/null 2>&1; rc=$?
expect "exit status" 12 $rc
expect "content kept" old "$(cat $d/f)"
expect "upload removed" 0 "$(leftovers $d)"

echo "7. disk fills up while writing in place"
d=/small/s7; mkdir $d; bytes 12000 o >$d/f; ln $d/f $d/g; chmod 600 $d/f; old=$(sum $d/f)
bytes 20000 n >$d/.f.servmgrbox-7.tmp; chmod 600 $d/.f.servmgrbox-7.tmp
bytes 16000 x >$d/filler
out=$(sh $S $d/f $d/.f.servmgrbox-7.tmp "$old" size:20000 auto 2>/dev/null); rc=$?
expect "exit status" 14 $rc
expect "old content restored" "$old" "$(sum $d/f)"
expect "backup path reported" "$d/.f.servmgrbox-7.tmp.bak" "$out"
expect "backup holds the old content" "$old" "$(sum "$out" 2>/dev/null)"
expect "backup is private" 600 "$(stat -c %a "$out" 2>/dev/null)"
rm -rf $d

echo "8. no room for the backup copy"
d=/small/s8; mkdir $d; bytes 12000 o >$d/f; ln $d/f $d/g; old=$(sum $d/f)
bytes 20000 n >$d/.f.servmgrbox-8.tmp; bytes 24000 x >$d/filler
sh $S $d/f $d/.f.servmgrbox-8.tmp "$old" size:20000 auto >/dev/null 2>&1; rc=$?
expect "exit status" 13 $rc
expect "content kept" "$old" "$(sum $d/f)"
expect "no leftovers" 0 "$(leftovers $d)"
rm -rf $d

echo "9. sha256sum is not installed"
d=$W/s9; mkdir $d; echo old >$d/f; echo new >$d/.f.servmgrbox-9.tmp
err=$(PATH=/nonexistent /bin/sh $S $d/f $d/.f.servmgrbox-9.tmp any size:4 auto 2>&1 >/dev/null); rc=$?
expect "exit status" 11 $rc
expect "names the program" "The server has no sha256sum command" "$err"
expect "content kept" old "$(cat $d/f)"

echo "10. private file stays private"
d=$W/s10; mkdir $d; echo secret >$d/key; chown owner1 $d/key; chmod 600 $d/key
(umask 077; echo secret2 >$d/.key.servmgrbox-10.tmp)
expect "upload unreadable to others" denied "$(su deploy1 -s /bin/sh -c "cat $d/.key.servmgrbox-10.tmp" >/dev/null 2>&1 && echo readable || echo denied)"
sh $S $d/key $d/.key.servmgrbox-10.tmp any size:8 auto >/dev/null; rc=$?
expect "exit status" 0 $rc
expect "owner and mode" "owner1:600" "$(stat -c '%U:%a' $d/key)"

echo "11. a symbolic link is refused"
d=$W/s11; mkdir $d; echo old >$d/real; ln -s real $d/link; echo new >$d/.link.servmgrbox-11.tmp
sh $S $d/link $d/.link.servmgrbox-11.tmp any size:4 auto >/dev/null 2>&1; rc=$?
expect "exit status" 16 $rc
expect "still a link" yes "$([ -L $d/link ] && echo yes || echo no)"
expect "content kept" old "$(cat $d/real)"

echo "12. upload stored outside the target directory"
d=$W/s12; mkdir $d $d/elsewhere; echo old >$d/f; chown owner1:shared $d/f; chmod 640 $d/f; echo new >$d/elsewhere/up.servmgrbox-12.tmp
out=$(sh $S $d/f $d/elsewhere/up.servmgrbox-12.tmp any size:4 inplace); rc=$?
expect "exit status" 0 $rc
expect "written in place" inplace "$out"
expect "owner, group, mode" "owner1:shared:640" "$(stat -c '%U:%G:%a' $d/f)"
expect "no leftovers" 0 "$(leftovers $d/elsewhere)"

echo "13. script cut short does nothing"
d=$W/s13; mkdir $d; echo old >$d/f; echo new >$d/.f.servmgrbox-13.tmp
head -c 3500 $S | sh -s -- $d/f $d/.f.servmgrbox-13.tmp any size:4 auto >/dev/null 2>&1; rc=$?
expect "fails" yes "$([ $rc -ne 0 ] && echo yes || echo no)"
expect "content kept" old "$(cat $d/f)"

echo "14. file with an ACL keeps it"
d=$W/s14; mkdir $d; echo old >$d/f
if command -v setfacl >/dev/null 2>&1 && setfacl -m u:deploy1:rw $d/f 2>/dev/null; then
  echo new >$d/.f.servmgrbox-14.tmp
  out=$(sh $S $d/f $d/.f.servmgrbox-14.tmp any size:4 auto); rc=$?
  expect "exit status" 0 $rc
  expect "written in place" inplace "$out"
  expect "ACL kept" 1 "$(getfacl -p $d/f 2>/dev/null | grep -c '^user:deploy1:rw-')"
else
  echo "  skip  setfacl is not available here"
fi

exit $failed
