#!/usr/bin/env bash
# Starts a built server image with the compose files and goes through the guide's commands
# (the amd64 build of a pull request, image.yml):
#   up, the first Admin, health through Caddy, both kinds of backup, a database copy
#   restored into the second Workspace while the first server runs, and update.sh
#   --no-pull with a changed and with a broken Caddyfile and with a server that turns
#   unhealthy.
# Without a registry the update's "docker compose pull" has nothing to fetch for Infall,
# and its "git pull" is left out: neither is checked here.
#
#   docker build -t infall:local . && bash scripts/smoke-image.sh infall:local
#
# It works on a copy of deploy/ under .dev/, as a compose project of its own
# (infall-smoke-<number>) on localhost ports 18080 and 18443 ($SMOKE_HTTP_PORT,
# $SMOKE_HTTPS_PORT), and removes its containers, volumes, network and folder at the end.
# The image and the Caddy image stay.
set -euo pipefail

IMAGE="${1:-}"
case "$IMAGE" in
*:*) ;;
*)
    echo "usage: smoke-image.sh <image>:<tag>" >&2
    exit 2
    ;;
esac
REPO="$(cd "$(dirname "$0")/.." && pwd)"
HTTP_PORT="${SMOKE_HTTP_PORT:-18080}"
HTTPS_PORT="${SMOKE_HTTPS_PORT:-18443}"

if docker compose version >/dev/null 2>&1; then
    compose() { docker compose "$@"; }
else
    compose() { docker-compose "$@"; }
fi

say() { printf '\n== %s\n' "$*"; }
die() {
    echo "smoke-image: $*" >&2
    exit 1
}

# Under the repository: Docker on a Mac does not share the system's temporary folders.
mkdir -p "$REPO/.dev"
WORK="$(mktemp -d "$REPO/.dev/smoke.XXXXXX")"
export COMPOSE_PROJECT_NAME="infall-smoke-$$"
export COMPOSE_FILE=compose.yaml:compose.second.yaml:compose.smoke.yaml
export INFALL_IMAGE="${IMAGE%:*}" INFALL_VERSION="${IMAGE##*:}"
export INFALL_DOMAIN=localhost INFALL_SECOND_DOMAIN=second.localhost
export INFALL_HTTP_PORT="$HTTP_PORT" INFALL_HTTPS_PORT="$HTTPS_PORT"
export INFALL_PUBLIC_ORIGIN="https://localhost:$HTTPS_PORT"
export INFALL_SECOND_PUBLIC_ORIGIN="https://second.localhost:$HTTPS_PORT"
export INFALL_SECRET_KEY="" INFALL_SECOND_SECRET_KEY=""

finish() {
    code=$?
    trap - EXIT
    cd "$WORK/deploy" 2>/dev/null && {
        [ "$code" = 0 ] || compose logs --tail 30 || true
        compose down -v --remove-orphans >/dev/null 2>&1 || true
    }
    cd "$REPO"
    rm -rf "$WORK"
    exit "$code"
}
trap finish EXIT
trap 'exit 130' INT TERM

docker image inspect "$IMAGE" >/dev/null 2>&1 || die "there is no image $IMAGE here; build it first"

mkdir "$WORK/deploy"
cp -R "$REPO/deploy/container" "$REPO/deploy/update.sh" "$REPO"/deploy/compose*.yaml "$WORK/deploy/"
cd "$WORK/deploy"
# update.sh wants a .env; the settings themselves are exported above.
: >.env
# The image exists only here: never ask a registry for it.
{
    echo "services:"
    for service in server server2 backup backup2; do
        printf '  %s:\n    pull_policy: never\n' "$service"
    done
} >compose.smoke.yaml

# The answer's headers and body, through Caddy with its own local certificate.
get() { # <host> <path> [curl options]
    curl -ksS -m 10 --resolve "$1:$HTTPS_PORT:127.0.0.1" "${@:3}" "https://$1:$HTTPS_PORT$2"
}
healthy() { # <host>
    for _ in $(seq 1 60); do
        case "$(get "$1" /api/health 2>/dev/null || true)" in
        '{"ok":true,"version":"'?*'"}') return 0 ;;
        esac
        sleep 1
    done
    return 1
}
# The status of a sign-in as the first Workspace's Admin.
sign_in() { # <host>
    printf '{"email":"admin@infall.test","password":"%s"}' "$PASSWORD" |
        get "$1" /api/auth/login -o /dev/null -w '%{http_code}' -H "Origin: https://$1:$HTTPS_PORT" \
            -H 'X-Infall-Request: 1' -H 'Content-Type: application/json' --data-binary @-
}

say "Start both Workspaces"
compose up -d
healthy localhost || die "the server does not answer through Caddy"
healthy second.localhost || die "the second server does not answer through Caddy"

say "The first Admin"
PASSWORD="$(head -c 18 /dev/urandom | base64 | tr '+/' 'xy')"
INFALL_ADMIN_PASSWORD="$PASSWORD" compose run --rm -T -e INFALL_ADMIN_PASSWORD server \
    create-admin --email admin@infall.test --name "Smoke Admin" </dev/null
[ "$(sign_in localhost)" = 200 ] || die "the Admin cannot sign in"
[ "$(sign_in second.localhost)" = 401 ] || die "the second Workspace is not separate"

say "Backups"
compose exec -T backup infall backup </dev/null
compose exec -T backup infall backup-database </dev/null
copy="$(compose exec -T backup sh -c 'cd /backups && ls infall-*.db.gz | tail -n 1' </dev/null | tr -d '\r')"
compose exec -T backup cat "/backups/$copy" </dev/null >"$WORK/copy.db.gz"

say "Restore into the second Workspace while the first server runs"
if compose run --rm -T --no-deps backup2 restore - <"$WORK/copy.db.gz" 2>"$WORK/refusal"; then
    die "restore went ahead while server2 was running"
fi
grep -q 'docker compose stop server2' "$WORK/refusal" || die "not the expected refusal: $(cat "$WORK/refusal")"
compose stop server2
compose run --rm -T --no-deps backup2 restore - <"$WORK/copy.db.gz"
compose up -d
healthy localhost || die "the first server stopped answering"
healthy second.localhost || die "the second server does not answer after the restore"
[ "$(sign_in second.localhost)" = 200 ] || die "the restored Admin cannot sign in to the second Workspace"

say "Update: a changed Caddyfile reaches the running Caddy"
# Written as git does it: a new file in place of the old one.
change_caddyfile() { # <line to add to every site>
    awk -v line="$1" '{print} /^\(infall\) \{$/ {print "\t" line}' container/Caddyfile >container/Caddyfile.new
    mv container/Caddyfile.new container/Caddyfile
}
cp container/Caddyfile "$WORK/Caddyfile.original"
change_caddyfile 'header X-Infall-Smoke "changed"'
sh ./update.sh --no-pull
healthy localhost || die "the server does not answer after the update"
get localhost /api/health -I | grep -qi '^x-infall-smoke: changed' || die "Caddy still has the old settings"

say "Update: a broken Caddyfile leaves the running Caddy alone"
cp "$WORK/Caddyfile.original" container/Caddyfile
change_caddyfile 'no_such_directive'
before="$(compose ps -q caddy)"
if sh ./update.sh --no-pull >"$WORK/update.out" 2>&1; then
    die "update.sh accepted a broken Caddyfile"
fi
cat "$WORK/update.out"
grep -q '^update: the Caddy settings are not valid' "$WORK/update.out" || die "not the expected message"
[ "$(compose ps -q caddy)" = "$before" ] || die "Caddy was replaced"
get localhost /api/health -I | grep -qi '^x-infall-smoke: changed' || die "the running Caddy changed"

say "Update: a server that turns unhealthy"
cp "$WORK/Caddyfile.original" container/Caddyfile
printf 'services:\n  server2:\n    healthcheck:\n      test: ["CMD", "false"]\n      interval: 1s\n      retries: 1\n      start_period: 0s\n' >compose.sick.yaml
export COMPOSE_FILE="$COMPOSE_FILE:compose.sick.yaml"
if sh ./update.sh --no-pull >"$WORK/update.out" 2>&1; then
    die "update.sh succeeded with an unhealthy server"
fi
cat "$WORK/update.out"
grep -q '^update: server2 is unhealthy' "$WORK/update.out" || die "not the expected message"
grep -q 'To go back' "$WORK/update.out" || die "no way back"
grep -q 'infall-server listening' "$WORK/update.out" || die "no server log"
healthy localhost || die "the healthy Workspace is not reachable"

say "The image passed"
