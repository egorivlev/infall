#!/usr/bin/env bash
# The light checks of deploy/ and the shell scripts (the "Deploy" job of ci.yml): these
# shell scripts with ShellCheck, scripts/test-entrypoint.sh, scripts/test-update.sh,
# scripts/test-release-scripts.sh, "docker compose config" for each way of running the compose files, and "caddy validate" of every Caddyfile with the
# Caddy image compose.yaml names.
#
#   bash scripts/check-deploy.sh
#
# A check whose program is not on this computer prints SKIPPED; with CI set, that fails.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1

failures=0
step() { printf '\n== %s\n' "$*"; }
failed() {
    echo "FAIL  $*"
    failures=$((failures + 1))
}
# The command's output only when it fails.
quiet() {
    local out
    out="$("$@" </dev/null 2>&1)" || {
        printf '%s\n' "$out"
        return 1
    }
}
skip() {
    echo "SKIPPED: $*"
    [ -z "${CI:-}" ] || failed "nothing may be skipped in CI"
}

step "shellcheck"
if command -v shellcheck >/dev/null 2>&1; then
    # SC1091: files sourced at run time are not there to follow. SC2015: "a && b || die" is
    # meant; older ShellChecks (Ubuntu 24.04 has 0.9.0) report every one.
    shellcheck -e SC1091,SC2015 scripts/*.sh deploy/*.sh deploy/container/*.sh || failed shellcheck
else
    skip "shellcheck is not installed"
fi

step "the container's entrypoint"
bash scripts/test-entrypoint.sh || failed scripts/test-entrypoint.sh

step "update.sh"
bash scripts/test-update.sh || failed scripts/test-update.sh

step "the release scripts"
bash scripts/test-release-scripts.sh || failed scripts/test-release-scripts.sh

step "compose files and Caddyfiles"
if docker compose version >/dev/null 2>&1; then
    compose=(docker compose)
elif command -v docker-compose >/dev/null 2>&1; then
    compose=(docker-compose)
else
    compose=()
    skip "neither \"docker compose\" nor \"docker-compose\" works"
fi
if [ "${#compose[@]}" -gt 0 ]; then
    # Stand-ins for .env; a real deploy/.env is not read.
    export INFALL_IMAGE=infall INFALL_VERSION=check INFALL_DOMAIN=infall.example.org \
        INFALL_SECOND_DOMAIN=lab.example.org INFALL_CLOUDFLARE_TOKEN=check
    project="infall-check-$$"
    check_compose() { # <override file or "">
        local files=(-f deploy/compose.yaml)
        [ -z "$1" ] || files+=(-f "deploy/$1")
        "${compose[@]}" -p "$project" --env-file /dev/null "${files[@]}" "${@:2}"
    }
    for extra in "" compose.second.yaml compose.cloudflare.yaml; do
        echo "compose.yaml ${extra:+with $extra}"
        check_compose "$extra" config --quiet || failed "compose config ${extra:-compose.yaml}"
    done
    if docker info >/dev/null 2>&1; then
        for extra in "" compose.second.yaml compose.cloudflare.yaml; do
            echo "caddy validate: compose.yaml ${extra:+with $extra}"
            quiet check_compose "$extra" run --rm --no-deps -T caddy \
                caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile ||
                failed "caddy validate ${extra:-compose.yaml}"
            check_compose "$extra" down -v >/dev/null 2>&1
        done
        echo "caddy validate: deploy/Caddyfile (the systemd route)"
        image="$(check_compose "" config --images | grep '^caddy:')"
        quiet docker run --rm -v "$PWD/deploy/Caddyfile:/etc/caddy/Caddyfile:ro" "$image" \
            caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile ||
            failed "caddy validate deploy/Caddyfile"
    else
        skip "caddy validate: Docker is not running"
    fi
fi

echo
[ "$failures" -eq 0 ] || {
    echo "$failures failed"
    exit 1
}
echo "deploy checks passed"
