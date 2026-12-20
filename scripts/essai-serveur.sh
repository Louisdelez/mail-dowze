#!/bin/zsh
# Essaie la synchronisation sur un serveur mail local, jetable, rempli de faux mails.
# Avec --garder : laisse le serveur tourner pour essayer l'app à la main.
set -euo pipefail
cd "${0:A:h}/.."

name=mail-dowze-essai
port=31993
starttls=31143
envoi=31465
envoi_starttls=31587
oauth=31443
oauth_controle=31480
work="$PWD/target/essai-serveur"
mkdir -p "$work/ssl"

# Autorité et certificat valables seulement pour ces essais.
if [[ ! -f "$work/ca.pem" ]]; then
    openssl req -x509 -newkey rsa:2048 -nodes -days 365 -subj "/CN=Essai Mail Dowze" \
        -keyout "$work/ca.key" -out "$work/ca.pem" 2>/dev/null
    openssl req -newkey rsa:2048 -nodes -subj "/CN=localhost" \
        -keyout "$work/ssl/tls.key" -out "$work/tls.csr" 2>/dev/null
    printf 'subjectAltName=DNS:localhost\nbasicConstraints=CA:FALSE\n' > "$work/tls.ext"
    openssl x509 -req -in "$work/tls.csr" -CA "$work/ca.pem" -CAkey "$work/ca.key" \
        -CAcreateserial -days 365 -extfile "$work/tls.ext" -out "$work/ssl/tls.crt" 2>/dev/null
    chmod 644 "$work/ssl/tls.key"
fi
[[ -f "$work/password" ]] || openssl rand -hex 12 > "$work/password"

export MAIL_DOWZE_EXTRA_CA="$work/ca.pem"
export MAIL_DOWZE_TEST_PORT=$port
export MAIL_DOWZE_TEST_STARTTLS_PORT=$starttls
export MAIL_DOWZE_TEST_PASSWORD="$(<"$work/password")"

export MAIL_DOWZE_TEST_SENDER_PORT=$envoi
export MAIL_DOWZE_TEST_SENDER_STARTTLS_PORT=$envoi_starttls
# Faux service de connexion par la page, à la place de Google.
export MAIL_DOWZE_TEST_OAUTH="https://localhost:$oauth"
export MAIL_DOWZE_GOOGLE_CLIENT_ID=essai

for pid in envoi oauth; do
    [[ -f "$work/$pid.pid" ]] && kill "$(<"$work/$pid.pid")" 2>/dev/null || true
done
docker rm -f $name >/dev/null 2>&1 || true
USER_PASSWORD="{PLAIN}$MAIL_DOWZE_TEST_PASSWORD" docker create --rm --name $name \
    -p 127.0.0.1:$port:31993 -p 127.0.0.1:$starttls:31143 -e USER_PASSWORD dovecot/dovecot:latest >/dev/null
# Copiés plutôt que partagés : Docker n'a pas toujours accès au disque du projet.
docker cp -q "$work/ssl" $name:/etc/dovecot/
# Jetons de connexion par la page, contrôlés auprès du faux service.
cat > "$work/oauth.conf" <<CONF
auth_mechanisms = plain login xoauth2 oauthbearer
passdb static {
  mechanisms_filter = plain login
}
passdb oauth2 {
  mechanisms_filter = xoauth2 oauthbearer
}
oauth2 {
  introspection_mode = post
  introspection_url = http://host.docker.internal:$oauth_controle/introspect
  username_attribute = email
}
CONF
docker cp -q "$work/oauth.conf" $name:/etc/dovecot/conf.d/oauth.conf
docker start $name >/dev/null
nohup python3 -I scripts/faux-oauth.py "$work" $oauth $oauth_controle > "$work/oauth.log" 2>&1 &
echo $! > "$work/oauth.pid"
nohup python3 -I scripts/faux-envoi.py "$work" $envoi $envoi_starttls $port $oauth_controle \
    > "$work/envoi.log" 2>&1 &
echo $! > "$work/envoi.pid"
[[ "${1:-}" == --garder ]] ||
    trap 'docker rm -f $name >/dev/null; kill "$(<"$work/envoi.pid")" "$(<"$work/oauth.pid")"' EXIT

for _ in {1..60}; do
    if echo | openssl s_client -connect localhost:$port 2>/dev/null | grep -q "BEGIN CERT"; then
        ready=1; break
    fi
    sleep 0.5
done
[[ -n "${ready:-}" ]] || { docker logs $name; exit 1; }

cargo test -p maildowze-mail server_tests -- --ignored
