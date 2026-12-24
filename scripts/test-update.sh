#!/usr/bin/env bash
# Checks what deploy/update.sh does when something does not start, without Docker: a copy of
# the script and a stand-in "docker" that answers for the compose project.
#
#   bash scripts/test-update.sh [<update.sh>]
set -uo pipefail
UPDATE="${1:-$(cd "$(dirname "$0")/.." && pwd)/deploy/update.sh}"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

failures=0
check() { # <what> <command...>
    local what="$1"
    shift
    if "$@" >/dev/null 2>&1; then
        echo "ok    $what"
    else
        echo "FAIL  $what"
        failures=$((failures + 1))
    fi
}
said() { grep -qF -- "$1" "$WORK/out"; }
did() { grep -qx -- "$1" "$WORK/calls"; }
did_not() { ! did "$1"; }

mkdir "$WORK/bin" "$WORK/deploy"
cp "$UPDATE" "$WORK/deploy/update.sh"
: >"$WORK/deploy/.env"
printf '#!/bin/sh\n' >"$WORK/bin/sleep"
# $SERVICES the servers; $UP: ok, always (every "up -d" fails) or once; $SICK the servers
# that are unhealthy; $STATE of a server's container ("" for none).
cat >"$WORK/bin/docker" <<'STUB'
#!/bin/sh
if [ "$1" = inspect ]; then
    case "$3" in
    *State.Status*) [ -n "$4" ] && echo "$STATE" ;;
    *) case " $SICK " in *" $4 "*) echo unhealthy ;; *) echo healthy ;; esac ;;
    esac
    exit
fi
shift
echo "$*" >>"$CALLS"
case "$*" in
"config --services") printf '%s\n' $SERVICES backup caddy ;;
"ps -a -q caddy") echo caddy-id ;;
"ps -a -q "*) [ -z "$STATE" ] || echo "$4" ;;
"logs "*) echo "the log of $4" ;;
"up -d")
    case "$UP" in
    always) exit 1 ;;
    once) [ -e "$CALLS.up" ] || { : >"$CALLS.up"; exit 1; } ;;
    esac
    ;;
esac
STUB
chmod +x "$WORK"/bin/*

update() { # <services> <up> <sick> <state>
    rm -f "$WORK/calls" "$WORK/calls.up"
    PATH="$WORK/bin:$PATH" SERVICES="$1" UP="$2" SICK="$3" STATE="$4" CALLS="$WORK/calls" \
        sh "$WORK/deploy/update.sh" --no-pull >"$WORK/out" 2>&1
}

echo "--- everything starts"
update server ok "" running
check "succeeds" test $? -eq 0

echo "--- the new server turns unhealthy, so \"up -d\" fails"
update server always server running
check "fails" test $? -ne 0
check "shows the server's log" said "the log of server"
check "says how to go back" said "To go back"
check "starts Caddy all the same" did "up -d --no-deps caddy"
check "leaves the backup job of that server alone" did_not "up -d --no-deps backup"

echo "--- one Workspace of two is unhealthy"
update "server server2" always server2 running
check "fails" test $? -ne 0
check "names the unhealthy one" said "server2 is unhealthy"
check "starts the healthy one's backup job" did "up -d --no-deps backup"
check "and Caddy" did "up -d --no-deps caddy"

echo "--- \"up -d\" fails for another reason"
update server always "" ""
check "fails" test $? -ne 0
check "says it is not the server's health" said "This is not the server's health"
update server always "" created
check "also when the container was made but never started" said "This is not the server's health"
update server always "" running
check "a healthy server and a second failure: says so" said "though the server is healthy"
check "and fails" test "$(tail -n 1 "$WORK/out" | grep -c '^update: Done')" = 0

echo "--- the server was only slow"
update server once "" running
check "succeeds" test $? -eq 0

echo
[ "$failures" -eq 0 ] || {
    echo "$failures failed"
    exit 1
}
echo "all passed"
