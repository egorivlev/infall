#!/usr/bin/env bash
# Checks scripts/check-release-version.sh and scripts/move-image-latest.sh without GitHub or
# a registry: a copy of the files the first one reads, and stand-ins for "gh" and "docker".
#
#   bash scripts/test-release-scripts.sh
set -uo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"
command -v python3 >/dev/null 2>&1 || {
    # Skipped by hand, a failure in CI (nothing may be skipped there).
    echo "SKIPPED: python3 is not installed"
    [ -z "${CI:-}" ]
    exit
}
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
run() { "$@" >"$WORK/out" 2>&1; }

echo "--- the version of a tag"
mkdir -p "$WORK/repo/scripts" "$WORK/repo/.github" "$WORK/repo/desktop/src-tauri" "$WORK/repo/crates/server"
cp "$REPO/scripts/check-release-version.sh" "$WORK/repo/scripts/"
cp "$REPO/.github/changelog-section.awk" "$WORK/repo/.github/"
for f in desktop/src-tauri/Cargo.toml crates/server/Cargo.toml; do
    printf '[package]\nname = "x"\nversion = "1.2.3"\n' >"$WORK/repo/$f"
done
printf '{"version": "1.2.3"}\n' >"$WORK/repo/desktop/src-tauri/tauri.conf.json"
printf '## [1.2.3] — 2026-01-01\n\nSomething.\n' >"$WORK/repo/CHANGELOG.md"
version_check() { GITHUB_OUTPUT="$WORK/outputs" run bash "$WORK/repo/scripts/check-release-version.sh" "$1"; }
version_check v1.2.3
check "a matching tag passes" test $? -eq 0
check "and gives the version" grep -qx 'version=1.2.3' "$WORK/outputs"
version_check v1.2.4
check "another version than the code's is refused" test $? -ne 0
version_check latest
check "a tag that is no version is refused" test $? -ne 0
printf '## [1.2.2] — 2026-01-01\n\nSomething.\n' >"$WORK/repo/CHANGELOG.md"
version_check v1.2.3
check "a version without a CHANGELOG section is refused" test $? -ne 0

echo "--- where \"latest\" points"
mkdir "$WORK/bin"
cat >"$WORK/bin/gh" <<'STUB'
#!/bin/sh
case "$*" in
*--exclude-drafts*--exclude-pre-releases*) printf '%s\n' $RELEASES ;;
*) exit 1 ;;
esac
STUB
cat >"$WORK/bin/docker" <<'STUB'
#!/bin/sh
case "$3" in
inspect) for i in $IMAGES; do [ "$4" = "img:$i" ] && exit 0; done; [ "$4" = img:latest ] ;;
create) echo "$5 <- $6" >>"$CREATED" ;;
esac
STUB
chmod +x "$WORK"/bin/*
move() { # <releases> <images>
    rm -f "$WORK/created"
    PATH="$WORK/bin:$PATH" RELEASES="$1" IMAGES="$2" CREATED="$WORK/created" IMAGE=img \
        WAIT_MINUTES=0 PAUSE_SECONDS=0 run bash "$REPO/scripts/move-image-latest.sh"
}
created() { [ "$(cat "$WORK/created" 2>/dev/null)" = "$1" ]; }

move "v0.9.3 v0.10.0 v0.9.9" "0.9.3 0.10.0 0.9.9"
check "the highest version, whatever was published last" created "img:latest <- img:0.10.0"
move "latest v0.9.3 v1.0.0-rc.1" "0.9.3 1.0.0-rc.1"
check "neither the tag \"latest\" nor a release candidate counts" created "img:latest <- img:0.9.3"
move "v0.9.3" ""
check "without the image it fails" test $? -ne 0
check "says what to do" said "run this workflow again"
check "and moves nothing" test ! -e "$WORK/created"
move "latest" ""
check "no version published: nothing to do" test $? -eq 0

echo
[ "$failures" -eq 0 ] || {
    echo "$failures failed"
    exit 1
}
echo "all passed"
