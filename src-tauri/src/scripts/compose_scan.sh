# Обход проектов Compose: службы, итоговая конфигурация и запущенные контейнеры
# каждого проекта за одно обращение по SSH. Параметров нет, прав root не нужно.
#
# Разделы обрамлены маркерами, по которым вывод делит compose.rs. `timeout` на
# каждую команду и общий срок в 120 секунд не дают одному сломанному проекту
# остановить весь обход. Скрипт рассчитан на POSIX sh.
runner=''; mode='none'
if command -v docker >/dev/null 2>&1 && docker compose version >/dev/null 2>&1; then runner='docker compose'; mode='services'; elif command -v docker-compose >/dev/null 2>&1; then runner='docker-compose'; mode='services'; elif command -v podman-compose >/dev/null 2>&1; then runner='podman-compose'; mode='states'; fi
printf '__SERVMGRBOX_COMPOSE_MODE__\t%s\n' "$mode"
[ -n "$runner" ] || exit 0
guard=''
command -v timeout >/dev/null 2>&1 && guard='timeout 15'
deadline=$(( $(date +%s 2>/dev/null || echo 0) + 120 ))
for root in "$HOME" /opt /srv /var/www; do [ -d "$root" ] && find "$root" -maxdepth 5 -type f \( -iname 'compose.yml' -o -iname 'compose.yaml' -o -iname 'docker-compose.yml' -o -iname 'docker-compose.yaml' -o -iname '*compose*.yml' -o -iname '*compose*.yaml' \) ! -iname '*override*.yml' ! -iname '*override*.yaml' 2>/dev/null; done | awk '
  # Одна папка — один проект: рядом с файлом стандартного имени остальные
  # относятся к нему же.
  BEGIN { split("compose.yaml compose.yml docker-compose.yml docker-compose.yaml", order, " "); for (i in order) rank[order[i]] = i }
  seen[$0]++ { next }
  { file = $0; sub(/.*\//, "", file); dir = substr($0, 1, length($0) - length(file)); paths[++n] = $0; dirs[n] = dir; ranks[n] = (file in rank) ? rank[file] : 9; if (!(dir in best) || ranks[n] < best[dir]) best[dir] = ranks[n] }
  END { for (i = 1; i <= n; i++) if (ranks[i] == best[dirs[i]]) print paths[i] }' | head -100 | while IFS= read -r path; do
  now=$(date +%s 2>/dev/null || echo 0)
  [ "$now" -ge "$deadline" ] && break
  printf '\n__SERVMGRBOX_COMPOSE_PROJECT__\t%s\n' "$path"
  printf '\n__SERVMGRBOX_COMPOSE_SERVICES__\n'
  $guard $runner -f "$path" config --services 2>/dev/null || true
  printf '\n__SERVMGRBOX_COMPOSE_CONFIG__\n'
  $guard $runner -f "$path" config --format json 2>/dev/null || $guard $runner -f "$path" config 2>/dev/null || true
  printf '\n__SERVMGRBOX_COMPOSE_RUNNING__\n'
  if [ "$mode" = 'states' ]; then $guard $runner -f "$path" ps --format '{{.State}}' 2>/dev/null || true; else $guard $runner -f "$path" ps --services 2>/dev/null || true; fi
done
exit 0
