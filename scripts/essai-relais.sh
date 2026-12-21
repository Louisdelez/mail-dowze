#!/bin/bash
# Essai du relais de bout en bout : PostgreSQL et serveur Mail Dowze sur ce Mac, puis le pont du
# téléphone qui s'y connecte avec un vrai compte. Tout est supprimé à la fin.
set -euo pipefail
cd "$(dirname "$0")/.."
work=target/essai-relais; mkdir -p "$work"
db=mail-dowze-pg-relais; port=55433; web=8089; server=http://localhost:$web
docker rm -f $db >/dev/null 2>&1 || true
docker run -d --name $db -e POSTGRES_PASSWORD=essai -e POSTGRES_USER=maildowze -e POSTGRES_DB=maildowze \
    -p 127.0.0.1:$port:5432 postgres:17-alpine >/dev/null
trap 'kill $(cat $work/serveur.pid 2>/dev/null) 2>/dev/null || true; docker rm -f $db >/dev/null' EXIT
(cd apps/serveur && cargo build -q)
for _ in $(seq 1 60); do docker exec $db pg_isready -q -U maildowze && break; sleep 0.5; done
DATABASE_URL=postgres://maildowze:essai@127.0.0.1:$port/maildowze BIND=127.0.0.1:$web PUBLIC_URL=$server \
    apps/serveur/target/debug/mail-dowze-serveur > $work/serveur.log 2>&1 &
echo $! > $work/serveur.pid
for _ in $(seq 1 60); do curl -sf $server/healthz >/dev/null && break; sleep 0.5; done
email=essai@relais.test; password="mot de passe d'essai"
curl -sf -H Content-Type:application/json -H "Origin: $server" $server/api/inscription \
    -d "{\"email\":\"$email\",\"motDePasse\":\"$password\"}" >/dev/null
token=$(curl -sf -H Content-Type:application/json $server/api/connexion \
    -d "{\"email\":\"$email\",\"motDePasse\":\"$password\",\"appareil\":{\"type\":\"ordinateur\",\"nom\":\"Mac\"}}" |
    python3 -I -c "import json,sys;print(json.load(sys.stdin)['jeton'])")
MAIL_DOWZE_TEST_SERVEUR=$server MAIL_DOWZE_TEST_JETON=$token MAIL_DOWZE_TEST_EMAIL=$email \
    MAIL_DOWZE_TEST_MOT_DE_PASSE=$password cargo test -p maildowze-bridge -- --ignored --nocapture relais
