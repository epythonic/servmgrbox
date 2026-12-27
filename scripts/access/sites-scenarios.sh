# Сценарии site_names.sh: имена сайтов из действующих настроек nginx и Apache.
# Запускаются в одноразовом контейнере от root через scripts/test-access.sh.
# Самих программ в контейнере нет: их место занимают заглушки, а настройки
# написаны так, как они бывают на серверах.
S=/scripts/site_names.sh
failed=0
export LC_ALL=C
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s: %s\n' "$1" "$2"; failed=1; }
# expect NAME WANTED ACTUAL: сравнить ожидаемое с полученным
expect() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "wanted [$2], got [$3]"; fi; }
# read_as USER: выполнить скрипт через stdin, как приложение
read_as() { su -s /bin/sh "$1" -c 'sh -s -- M1' <$S >/tmp/out 2>/tmp/err; }
# of NAME: строки одной части через пробел
of() { awk -v name="$1" '/^M1 / { on = ($2 == name); next } on' /tmp/out | paste -s -d ' ' -; }
# parts: какие части есть
parts() { sed -n 's/^M1 //p' /tmp/out | paste -s -d ' ' -; }
# program NAME TEXT: заглушка программы, которая пишет TEXT в stderr
program() { printf '#!/bin/sh\necho "%s" >&2\n' "$2" >"/usr/local/sbin/$1"; chmod 755 "/usr/local/sbin/$1"; }

adduser -D visitor >/dev/null 2>&1 || useradd visitor
mkdir -p /usr/local/sbin

echo "1. no web server"
read_as visitor
expect "nothing but the end" "end" "$(parts)"
mkdir -p /etc/nginx
echo 'server_name left.example;' >/etc/nginx/nginx.conf
read_as visitor
expect "settings without the program are not read" "end" "$(parts)"

echo "2. nginx"
program nginx 'configure arguments: --prefix=/etc/nginx --conf-path=/etc/nginx/nginx.conf --with-x'
mkdir -p /etc/nginx/sites-available /etc/nginx/sites-enabled /etc/nginx/conf.d /etc/nginx/snippets
cat >/etc/nginx/nginx.conf <<'CONF'
user www-data; # server_name comment.example;
events { worker_connections 768; }
http {
    log_format main '$remote_addr "$request"; server_name quoted.example; #';
    include /etc/nginx/mime.types;
    include conf.d/*.conf;
    include /etc/nginx/sites-enabled/*;
    server { listen 80 default_server; server_name _; return 444; }
}
CONF
printf 'types {\n  text/html html;\n}\n' >/etc/nginx/mime.types
cat >/etc/nginx/sites-available/shop <<'CONF'
server {
    listen 443 ssl;
    server_name
        shop.example.ru   # основной
        www.shop.example.ru
        *.cdn.example.ru;
    include snippets/secret.conf;
    location / { proxy_pass http://127.0.0.1:${port}; proxy_set_header X-Token "hunter2 server_name fake.example;"; }
}
CONF
echo 'server { server_name disabled.example; }' >/etc/nginx/sites-available/old
ln -sf ../sites-available/shop /etc/nginx/sites-enabled/shop
cat >/etc/nginx/snippets/secret.conf <<'CONF'
auth_basic_user_file /etc/nginx/passwords;
set $api_key "s3cr3t-value";
include snippets/secret.conf;
include snippets/missing-*.conf;
CONF
cat >/etc/nginx/conf.d/lua.conf <<'CONF'
server {
    server_name "quoted-name.example" ~^(?<sub>\w+)\.regex\.example$ $hostname;
    content_by_lua_block {
        -- it's a comment; server_name lua.example;
        if ngx.var.x then ngx.say("}") end }
    }
    location ~ \.php$ { fastcgi_param PASS 'a\'b;'; }
}
server { server_name after-lua.example; }
CONF
read_as visitor
expect "nothing in stderr" "" "$(cat /tmp/err)"
expect "every part" "nginx nginx-unread end" "$(parts)"
got="$(of nginx)"
for name in shop.example.ru www.shop.example.ru quoted-name.example after-lua.example; do
  case " $got " in *" $name "*) ok "$name is found" ;; *) bad "$name is found" "$got" ;; esac
done
case " $got " in *' *.cdn.example.ru '*) ok "a wildcard name stays as it is" ;; *) bad "a wildcard name stays as it is" "$got" ;; esac
for name in disabled.example comment.example quoted.example fake.example lua.example left.example _ '$hostname'; do
  case " $got " in *" $name "*) bad "$name is not a site" "$got" ;; *) ok "$name is not a site" ;; esac
done
expect "a circle of includes ends" "0" "$(of nginx-unread)"
expect "no secrets in the answer" 0 "$(grep -c 'hunter2\|s3cr3t\|passwords\|a.b;' /tmp/out)"

echo "3. closed files"
echo 'server { server_name closed.example; }' >/etc/nginx/sites-available/closed
ln -sf ../sites-available/closed /etc/nginx/sites-enabled/closed
chmod 600 /etc/nginx/sites-available/closed
read_as visitor
expect "a closed file is counted" "1" "$(of nginx-unread)"
case " $(of nginx) " in *' shop.example.ru '*) ok "the others are read" ;; *) bad "the others are read" "$(of nginx)" ;; esac
read_as root
expect "root reads it" "0" "$(of nginx-unread)"
case " $(of nginx) " in *' closed.example '*) ok "and finds its name" ;; *) bad "and finds its name" "$(of nginx)" ;; esac
ln -sf /nowhere /etc/nginx/sites-enabled/broken
read_as root
expect "a broken link is counted" "1" "$(of nginx-unread)"
rm /etc/nginx/sites-enabled/broken
chmod 700 /etc/nginx/sites-enabled
read_as visitor
expect "a closed folder is counted" "1" "$(of nginx-unread)"
chmod 755 /etc/nginx/sites-enabled
chmod 600 /etc/nginx/nginx.conf
read_as visitor
expect "a closed main file is counted" "1" "$(of nginx-unread)"
expect "and no name is made up" "" "$(of nginx)"
chmod 644 /etc/nginx/nginx.conf

mkfifo /etc/nginx/conf.d/pipe.conf
timeout 10 sh -s -- M1 <$S >/tmp/out 2>/dev/null
expect "a pipe does not stop the reading" 0 $?
expect "and is counted" "1" "$(of nginx-unread)"
rm /etc/nginx/conf.d/pipe.conf

echo "4. too many files"
i=0
while [ $i -lt 1010 ]; do echo "server { server_name n$i.example; }" >/etc/nginx/conf.d/many$i.conf; i=$((i + 1)); done
read_as visitor
expect "the limit is named" 1 "$(grep -c '^M1 cut$' /tmp/out)"
rm -f /etc/nginx/conf.d/many*.conf

echo "5. Apache of Debian"
program apache2 'Server version'
mkdir -p /etc/apache2/sites-enabled /etc/apache2/sites-available /etc/apache2/extra
cat >/etc/apache2/apache2.conf <<'CONF'
# ServerName commented.example
ServerName main.example:80
IncludeOptional sites-enabled/*.conf
Include extra
CONF
cat >/etc/apache2/sites-available/blog.conf <<'CONF'
<VirtualHost *:443>
  servername https://blog.example:443
  ServerAlias www.blog.example \
              "old.blog.example" ${UNKNOWN}
  SetEnv DB_PASSWORD hunter2
  # ServerAlias hidden.example
</VirtualHost>
CONF
ln -sf ../sites-available/blog.conf /etc/apache2/sites-enabled/blog.conf
echo 'ServerName off.example' >/etc/apache2/sites-available/off.conf
echo 'ServerAlias folder.example' >/etc/apache2/extra/any
read_as visitor
expect "both servers" "nginx nginx-unread apache apache-unread end" "$(parts)"
expect "names of Apache" "blog.example folder.example main.example old.blog.example www.blog.example" "$(of apache | tr ' ' '\n' | sort | paste -s -d ' ' -)"
expect "no secrets of Apache" 0 "$(grep -c hunter2 /tmp/out)"

echo "6. Apache with its own ServerRoot"
rm -r /etc/apache2
mkdir -p /etc/httpd/conf /srv/web/conf.d
program httpd x
printf 'ServerRoot "/srv/web"\nIncludeOptional conf.d/*.conf\n' >/etc/httpd/conf/httpd.conf
echo 'ServerName root.example' >/srv/web/conf.d/a.conf
read_as visitor
expect "includes go from ServerRoot" "root.example" "$(of apache)"

echo "7. a wrong mark"
sh -s -- 'a b' <$S >/tmp/out 2>/dev/null
expect "exit status" 64 $?

exit $failed
