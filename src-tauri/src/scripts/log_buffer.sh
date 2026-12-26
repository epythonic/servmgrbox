# Последние строки памяти syslogd и новые вслед за ними, для BusyBox: его logread
# отдаёт только всю память сразу.
#
#   LINES
#
# Ничего не меняет и сам не заканчивается: его завершает log_follow.sh.
total=$(logread | wc -l)
# awk, а не tail и sed: в BusyBox они придерживают строки, и новые не показались
# бы, пока их не накопится много.
logread -F | awk -v skip="$((total - $1))" 'NR > skip { print; fflush() }'
