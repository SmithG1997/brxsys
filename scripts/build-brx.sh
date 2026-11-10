#!/bin/sh
# Builds a package's .brx: a zip with manifest.json, the icon and image.tar (`docker save` format).
#
# Usage: scripts/build-brx.sh <project dir> [platform]
#   e.g. scripts/build-brx.sh agent linux/arm64
#
# The image is built from <project>/.docker/Dockerfile with the repo root as context, for one
# platform (the Docker host's by default), and written to <project>/dist/<name>-<version>-<arch>.brx.
# The builder is buildx's current one, or BUILDX_BUILDER. Needs docker buildx, jq and bsdtar.
set -eu

project=${1:?usage: $0 <project dir> [platform]}
root=$(cd "$(dirname "$0")/.." && pwd)
project=$(cd "$project" && pwd)
platform=${2:-$(docker version -f '{{.Server.Os}}/{{.Server.Arch}}')}
arch=${platform#*/}
arch=$(echo "$arch" | tr / -)

manifest="$project/manifest.json"
name=$(jq -er .name "$manifest")
version=$(jq -er .version "$manifest")
icon=$(jq -er .icon "$manifest")
icon=${icon#./}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Exported straight to a file (no --load), so the build leaves no image or tag on the host. The
# system retags on install, so the tag only names it.
docker buildx build \
    --platform "$platform" \
    --file "$project/.docker/Dockerfile" \
    --output "type=docker,dest=$work/image.tar,name=brxsys/$name:latest" \
    "$root"

cp "$manifest" "$work/manifest.json"
mkdir -p "$work/$(dirname "$icon")"
cp "$project/$icon" "$work/$icon"

out="$project/dist/$name-$version-$arch.brx"
mkdir -p "$project/dist"
rm -f "$out"
bsdtar --format zip -cf "$out" -C "$work" manifest.json "$icon" image.tar
echo "built $out"
