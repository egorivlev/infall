#!/bin/sh
# Bring this Infall Team server up to date: the deploy files, then the image.
# Run it from anywhere; it works in the folder it is in (README.md, "Upgrade").
#
#   ./update.sh              update the deploy files (git pull), back up, pull, restart
#   ./update.sh --no-pull    the same without git pull (a copy of this folder made without git)
#
# What it does, in order:
#   1. git pull --ff-only, when this folder is a git checkout. It stops on local edits to
#      tracked files rather than merging them; .env is not tracked and is never touched.
#   2. A Workspace file now, made by the version that is running (before anything changes).
#   3. docker compose pull: the version .env names (INFALL_VERSION; "latest" is the newest).
#   4. Checks the Caddy settings on disk with the Caddy that will read them. If they are
#      not valid it stops here: nothing is restarted and the running Caddy stays as it is.
#   5. docker compose up -d: only what changed is recreated. Before a different server opens
#      the database, the image itself copies it into /data/pre-upgrade/ first. Then it waits
#      until the server reports healthy.
#   6. Replaces the Caddy container, every time, and checks that it is up. Compose does not
#      do that by itself when only a mounted file changed, and the running Caddy would keep
#      the old settings. The site is not reachable for a second or two.
# Going back to an earlier version: README.md, "Upgrade".
set -eu

main() {
    cd "$(dirname "$0")"
    [ -f .env ] || die "no .env here. Copy .env.example to .env and fill it in first (README.md, \"Steps\")."

    if docker compose version >/dev/null 2>&1; then
        compose() { docker compose "$@"; }
    elif command -v docker-compose >/dev/null 2>&1; then
        compose() { docker-compose "$@"; }
    else
        die "neither \"docker compose\" nor \"docker-compose\" works. Install Docker's Compose plugin."
    fi

    if [ "${1:-}" != "--no-pull" ] && git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
        say "Getting the newest deploy files (git pull)…"
        before="$(git rev-parse HEAD)"
        git pull --ff-only || die "git pull did not go through (see above). Nothing else was done."
        if [ "$(git rev-parse HEAD)" != "$before" ] \
            && ! git diff --quiet "$before" HEAD -- update.sh; then
            say "update.sh itself changed; running the new one."
            exec ./update.sh --no-pull
        fi
    fi

    # One backup job per Workspace on this machine: backup, and backup2 with
    # compose.second.yaml.
    made=no
    for job in $(compose ps --services --status running 2>/dev/null | grep '^backup' || true); do
        say "Making a Workspace file with the version that is running now ($job)…"
        compose exec -T "$job" infall backup \
            || die "the backup did not work (see above). Nothing was updated."
        made=yes
    done
    [ "$made" = yes ] \
        || say "The backup service is not running, so no Workspace file now (first start?)."

    say "Pulling the images .env names…"
    compose pull

    caddy=no
    ! compose config --services | grep -qx caddy || caddy=yes
    if [ "$caddy" = yes ]; then
        say "Checking the Caddy settings…"
        # A container of its own, with the files as they are on disk now.
        compose run --rm --no-deps -T caddy \
            caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile </dev/null \
            || die "the Caddy settings are not valid (see above). Nothing was restarted: the server and Caddy run as before."
        caddy_before="$(compose ps -a -q caddy)"
    fi

    say "Starting what changed…"
    # "up -d" also fails when a new server turns unhealthy, since Caddy and the backup job
    # wait for it: the server's log and the way back come from the loop below, not from here.
    up=ok
    compose up -d || up=failed

    # Only the server is waited for: the backup service checks itself once an hour.
    say "Waiting for the server to be healthy (up to 3 minutes)…"
    # Every Workspace's server: server, and server2 with compose.second.yaml.
    healthy="" sick=""
    for srv in $(compose config --services | grep '^server'); do
        status=starting
        for _ in $(seq 1 36); do
            id="$(compose ps -a -q "$srv")"
            # A server "up -d" did not even start says nothing about its health.
            if [ "$up" = failed ]; then
                case "$(docker inspect -f '{{.State.Status}}' "$id" 2>/dev/null || true)" in
                '' | created)
                    die "\"docker compose up\" did not go through (see above) and $srv was not started. This is not the server's health: put right what it names and run ./update.sh again."
                    ;;
                esac
            fi
            status="$(docker inspect -f '{{.State.Health.Status}}' "$id" 2>/dev/null || echo starting)"
            [ "$status" = healthy ] && break
            [ "$status" = unhealthy ] && break
            sleep 5
        done
        if [ "$status" = healthy ]; then
            healthy="$healthy $srv"
        else
            sick="$sick $srv"
            sick_status="$status"
        fi
    done

    if [ -n "$sick" ]; then
        # Keep reachable what works: Caddy, and the backup job of a healthy Workspace,
        # may not have been started because another server is not healthy.
        for srv in $healthy; do
            compose up -d --no-deps "backup${srv#server}" || true
        done
        [ "$caddy" != yes ] || compose up -d --no-deps caddy || true
        compose ps
        for srv in $sick; do
            compose logs --tail 30 "$srv"
        done
        die "${sick# } is $sick_status (log above). To go back: README.md, \"Upgrade\"."
    fi

    # The servers are healthy after all (a long start, say): start what waited for them.
    if [ "$up" = failed ]; then
        compose up -d \
            || die "\"docker compose up\" did not go through (see above), though the server is healthy. Put right what it names and run ./update.sh again."
    fi

    if [ "$caddy" = yes ]; then
        restart_caddy "$caddy_before"
    fi

    compose ps
    version="$(compose exec -T server printenv INFALL_VERSION 2>/dev/null || echo unknown)"
    say "Done. The server runs Infall $version."
}

# Caddy reads its settings from files mounted into its container, and a file that "git pull"
# replaced is not the file the running container has: only a new container gets it. "up -d"
# may have made one already (its image or environment changed); $1 is the id from before.
restart_caddy() {
    if [ -z "$1" ] || [ "$(compose ps -a -q caddy)" = "$1" ]; then
        say "Restarting Caddy so that it reads its settings…"
        compose up -d --no-deps --force-recreate caddy \
            || die "Caddy could not be started (see above). The server is updated; the site is not reachable until Caddy runs."
    fi
    # Caddy's own admin address, inside the container, answers once the settings are loaded.
    # (127.0.0.1: "localhost" is ::1 to the image's wget, where Caddy does not listen.)
    for _ in $(seq 1 15); do
        sleep 2
        if compose exec -T caddy wget -q -O /dev/null http://127.0.0.1:2019/config/ </dev/null 2>/dev/null; then
            return 0
        fi
    done
    compose ps
    compose logs --tail 30 caddy
    die "Caddy is not up (log above). The server is updated; the site is not reachable until Caddy runs."
}

say() { printf 'update: %s\n' "$*"; }
die() { printf 'update: %s\n' "$*" >&2; exit 1; }

# The whole script is read before main runs, so a git pull that changes this file
# cannot change it under the running shell.
main "$@"
