#!/usr/bin/env bash
# Checks what deploy/container/entrypoint.sh does around backup and restore, without
# Docker: temporary folders, sqlite3, and stand-ins for the running server.
#
#   bash scripts/test-entrypoint.sh [<deploy folder>]
set -uo pipefail

DEPLOY="${1:-$(cd "$(dirname "$0")/../deploy" && pwd)}"
# A missing program: skipped by hand, a failure in CI (nothing may be skipped there).
skip() {
    echo "SKIPPED: $*"
    [ -z "${CI:-}" ]
}
for tool in sqlite3 gzip; do
    command -v "$tool" >/dev/null 2>&1 || {
        skip "$tool is not installed"
        exit
    }
done
WORK="$(mktemp -d)"
LISTENER=""
trap '[ -z "$LISTENER" ] || kill "$LISTENER" 2>/dev/null; rm -rf "$WORK"' EXIT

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
absent() { [ -z "$(find "$1" -mindepth 1 -name "$2" 2>/dev/null)" ]; }
rows() { [ "$(sqlite3 "$1" 'SELECT group_concat(x) FROM t;')" = "$2" ]; }
said() { grep -q -- "$1" "$WORK/out"; }
unsaid() { ! said "$1"; }

# The entrypoint's functions without its last "case", which would run a command.
sed '/^command="\${1:-serve}"/,$d' "$DEPLOY/container/entrypoint.sh" >"$WORK/lib.sh"
# One function in a fresh shell, "set -e" as in the image. $RUNNING is the host name of the
# one server that runs. prune is left out: it needs GNU find.
cat >"$WORK/run.sh" <<'RUN'
. "$LIB"
health() { [ "$1" = "${RUNNING:-}" ]; }
answers() { [ "$1" = "${RUNNING:-}" ]; }
prune() { :; }
SERVER_BIN="$STUBS/server"
"$@"
RUN
mkdir "$WORK/stubs" "$WORK/broken-gzip" "$WORK/broken-sqlite"
# shellcheck disable=SC2016 # $2 is for the stub to expand
printf '#!/bin/sh\nexec sqlite3 "$2" "CREATE TABLE t(x);"\n' >"$WORK/stubs/server"
# Like a full disk: part of the output is written, then the program fails.
cat >"$WORK/broken-gzip/gzip" <<'STUB'
#!/bin/sh
for last; do :; done
echo part >"$last.gz"
exit 1
STUB
cat >"$WORK/broken-sqlite/sqlite3" <<'STUB'
#!/bin/sh
case "$2" in
.backup*)
    out="${2#*\'}"
    echo part >"${out%\'}"
    exit 1
    ;;
esac
STUB
chmod +x "$WORK"/stubs/* "$WORK"/broken-*/*

run() { # <dir> <function> [args...]
    local dir="$1"
    shift
    INFALL_DB="$dir/data/infall.db" INFALL_BACKUP_DIR="$dir/backups" LIB="$WORK/lib.sh" \
        STUBS="$WORK/stubs" bash "$WORK/run.sh" "$@" >"$WORK/out" 2>&1
}

# A data folder as an unclean stop leaves it ("old" in the database, "latest" only in the
# -wal), and a database copy to restore.
fresh() { # <name>
    local dir="$WORK/$1"
    mkdir -p "$dir/data" "$dir/backups"
    sqlite3 "$dir/live.db" >/dev/null <<SQL
PRAGMA journal_mode=WAL;
PRAGMA wal_autocheckpoint=0;
CREATE TABLE t(x);
INSERT INTO t VALUES('old');
PRAGMA wal_checkpoint(TRUNCATE);
INSERT INTO t VALUES('latest');
.system cp '$dir/live.db' '$dir/data/infall.db'
.system cp '$dir/live.db-wal' '$dir/data/infall.db-wal'
SQL
    sqlite3 "$dir/backups/copy.db" "CREATE TABLE t(x); INSERT INTO t VALUES('restored');"
    echo "$dir"
}
kept() { find "$1/data" -name 'infall.db.before-restore-*' ! -name '*-wal' ! -name '*-shm'; }

# The INFALL_SERVER_HOST compose.second.yaml gives a service.
host_of() { # <service>
    awk -v s="  $1:" '$0 == s {f = 1; next} /^  [^ #]/ || /^[^ #]/ {f = 0}
        f && $1 == "INFALL_SERVER_HOST:" {print $2}' "$DEPLOY/compose.second.yaml"
}

echo "--- restore finds the right server"
for service in backup2 server2; do
    d="$(fresh "second-$service")"
    host="$(host_of "$service")"
    RUNNING=server2 INFALL_SERVER_HOST="$host" run "$d" restore copy.db
    check "$service refuses while server2 runs" test $? -ne 0
    check "$service names server2 as the one to stop" said 'docker compose stop server2$'
    check "$service left the database alone" test -z "$(kept "$d")"
    RUNNING=server INFALL_SERVER_HOST="$host" run "$d" restore copy.db
    check "$service restores while only the first server runs" test $? -eq 0
done
d="$(fresh first)"
RUNNING=server run "$d" restore copy.db
check "backup refuses while server runs" test $? -ne 0
check "backup names server as the one to stop" said 'docker compose stop server$'

for service in server backup; do
    check "compose.yaml says which server $service works for" \
        test "$(awk -v s="  $service:" '$0 == s {f = 1; next} /^  [^ #]/ || /^[^ #]/ {f = 0}
            f && $1 == "INFALL_SERVER_HOST:" {print $2}' "$DEPLOY/compose.yaml")" = server
done
# Compose files from before INFALL_SERVER_HOST: the variable is not there at all.
for running in server server2; do
    d="$(fresh "unnamed-$running")"
    RUNNING="$running" run "$d" restore copy.db
    check "not told which server: refuses while $running runs" test $? -ne 0
    check "not told which server: names $running" said "docker compose stop $running\$"
done

echo "--- what restore sets aside"
d="$(fresh wal)"
run "$d" restore copy.db
check "restore succeeds" test $? -eq 0
check "the restored database is the copy" rows "$d/data/infall.db" restored
check "no old -wal or -shm beside it" absent "$d/data" 'infall.db-*'
old="$(kept "$d")"
mkdir "$d/look"
cp "$d"/data/infall.db.before-restore-* "$d/look/"
check "the kept copy has the work that was only in the -wal" rows "$d/look/${old##*/}" old,latest
run "$d" restore "$old"
check "restoring the kept copy succeeds" test $? -eq 0
check "restoring the kept copy brings the latest work back" rows "$d/data/infall.db" old,latest

d="$(fresh damaged)"
echo "not a database" >"$d/data/infall.db"
echo "its wal" >"$d/data/infall.db-wal"
run "$d" restore copy.db
check "restore over a damaged database succeeds" test $? -eq 0
check "the damaged database's -wal is kept with it" grep -q "its wal" "$(kept "$d")-wal"
check "the restored database is the copy" rows "$d/data/infall.db" restored

d="$(fresh alone)"
rm "$d/data/infall.db"
run "$d" restore copy.db
check "a -wal left without its database is kept, not deleted" \
    test -n "$(find "$d/data" -name 'infall.db.before-restore-*-wal')"
check "and not applied to the restored database" rows "$d/data/infall.db" restored

echo "--- a backup that fails"
d="$(fresh gzip)"
PATH="$WORK/broken-gzip:$PATH" INFALL_BACKUP_DATABASE=yes run "$d" daily_backup
check "the Workspace file is reported as failed" said 'the Workspace file failed'
check "the database copy is reported as failed" said 'the database copy failed'
check "nothing is reported as written" unsaid 'infall: wrote'
check "no file that looks finished" absent "$d/backups" 'infall-*'
check "no temporary folder left" absent "$d/backups" '.tmp.*'
d="$(fresh sqlite)"
mkdir "$d/data/pre-upgrade"
PATH="$WORK/broken-sqlite:$PATH" run "$d" copy_db "$d/data/infall.db" "$d/data/pre-upgrade/infall-x.db"
check "a failed copy reports failure" test $? -ne 0
check "and leaves no file" absent "$d/data/pre-upgrade" '*'
run "$d" copy_db "$d/data/infall.db" "$d/data/pre-upgrade/infall-x.db"
check "a sound copy is made" rows "$d/data/pre-upgrade/infall-x.db" old,latest

echo "--- what a cut-off copy before an upgrade leaves"
d="$(fresh cut-off)"
mkdir "$d/data/pre-upgrade"
echo part >"$d/data/pre-upgrade/infall-x.db.part"
echo part >"$d/data/pre-upgrade/infall-x.db.part-wal"
echo whole >"$d/data/pre-upgrade/infall-w.db"
run "$d" guard_upgrade
check "the next start removes it" absent "$d/data/pre-upgrade" '*.part*'
check "and keeps the finished copies" test -f "$d/data/pre-upgrade/infall-w.db"

echo "--- looking for a running server"
probe() { bash -c '. "$1" && answers "$2" "$3"' _ "$WORK/lib.sh" "$1" "$2"; }
check "answers exists" grep -q '^answers()' "$WORK/lib.sh"
no_server() { ! probe "$1" "$2" 2>"$WORK/out" && [ ! -s "$WORK/out" ]; }
check "a name that does not resolve is no server, silently" no_server no-such-host.invalid 8787
if command -v python3 >/dev/null 2>&1; then
    # Listens and never answers, as a server that is busy or unhealthy.
    python3 -I -c 'import socket,time
s=socket.socket(); s.bind(("127.0.0.1",0)); s.listen(); print(s.getsockname()[1],flush=True); time.sleep(60)' >"$WORK/port" &
    LISTENER=$!
    disown
    for _ in 1 2 3 4 5 6 7 8 9 10; do
        [ -s "$WORK/port" ] && break
        sleep 0.5
    done
    check "a server that listens but is not healthy counts" probe 127.0.0.1 "$(cat "$WORK/port")"
else
    skip "a listening server (python3 is not installed)" || failures=$((failures + 1))
fi

echo
[ "$failures" -eq 0 ] || {
    echo "$failures failed"
    exit 1
}
echo "all passed"
