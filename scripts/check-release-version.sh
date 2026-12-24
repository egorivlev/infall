#!/usr/bin/env bash
# Whether a version tag may be released: the tag, desktop/src-tauri/Cargo.toml,
# tauri.conf.json and crates/server/Cargo.toml name the same version, and CHANGELOG.md has a
# section for it. release.yml and image.yml run it before they publish anything.
#
#   bash scripts/check-release-version.sh v1.2.3
#
# In GitHub Actions it also sets the step's outputs "tag" and "version".
set -euo pipefail
cd "$(dirname "$0")/.."

TAG="${1:-}"
case "$TAG" in
v[0-9]*) ;;
*)
    echo "::error::$TAG is not a version tag (v1.2.3)"
    exit 1
    ;;
esac
version="${TAG#v}"

package_version() {
    awk '/^\[/ { p = ($0 == "[package]") } p && /^version[[:space:]]*=/ { gsub(/[" ]/, ""); sub(/^version=/, ""); print; exit }' "$1"
}
desktop="$(package_version desktop/src-tauri/Cargo.toml)"
server="$(package_version crates/server/Cargo.toml)"
conf="$(python3 -c 'import json; print(json.load(open("desktop/src-tauri/tauri.conf.json"))["version"])')"
echo "tag $version, desktop $desktop, tauri.conf.json $conf, server $server"
for v in "$desktop" "$conf" "$server"; do
    [ "$v" = "$version" ] || {
        echo "::error::the tag says $version but the code says $desktop (desktop), $conf (tauri.conf.json), $server (server); bump the version first"
        exit 1
    }
done

notes="$(awk -v v="$version" -f .github/changelog-section.awk CHANGELOG.md)"
[ -n "$notes" ] || {
    echo "::error::CHANGELOG.md has no '## [$version]' section"
    exit 1
}
printf '%s\n' "$notes"

if [ -n "${GITHUB_OUTPUT:-}" ]; then
    printf 'tag=%s\nversion=%s\n' "$TAG" "$version" >>"$GITHUB_OUTPUT"
fi
