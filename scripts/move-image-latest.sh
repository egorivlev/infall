#!/usr/bin/env bash
# Points the image tag "latest" at the newest published release's image, without building
# anything (image-latest.yml). "Newest" is the highest version among the published releases
# that are not pre-releases, not the one that was published last: so publishing an older
# version afterwards leaves "latest" where it is. The moving pre-release tagged "latest"
# (latest.yml) is not a version and does not count.
#
#   IMAGE=ghcr.io/egorivlev/infall bash scripts/move-image-latest.sh
#
# Needs "gh" (GH_TOKEN, in the repository or GH_REPO) and "docker" signed in to the
# registry. A release can be published before its image is there: it waits
# $WAIT_MINUTES (60) for it.
set -euo pipefail

: "${IMAGE:?set IMAGE to the image name, without a tag}"
WAIT_MINUTES="${WAIT_MINUTES:-60}"
PAUSE_SECONDS="${PAUSE_SECONDS:-60}"

tags="$(gh release list --exclude-drafts --exclude-pre-releases --limit 500 --json tagName --jq '.[].tagName')"
version="$(printf '%s\n' "$tags" | sed -nE 's/^v([0-9]+\.[0-9]+\.[0-9]+)$/\1/p' |
    sort -t. -k1,1n -k2,2n -k3,3n | tail -n 1)"
[ -n "$version" ] || {
    echo "No published release of a version: \"latest\" stays as it is."
    exit 0
}
echo "The newest published release is $version."

deadline=$((SECONDS + WAIT_MINUTES * 60))
until docker buildx imagetools inspect "$IMAGE:$version" >/dev/null 2>&1; do
    if [ "$SECONDS" -ge "$deadline" ]; then
        echo "::error::there is no image $IMAGE:$version. When image.yml has pushed it, run this workflow again (Actions, \"Image latest\", Run workflow)."
        exit 1
    fi
    echo "Waiting for $IMAGE:$version…"
    sleep "$PAUSE_SECONDS"
done

docker buildx imagetools create -t "$IMAGE:latest" "$IMAGE:$version"
docker buildx imagetools inspect "$IMAGE:latest"
