#!/bin/sh
# Makes a package's .brx from the image CI pushed, instead of building it (see build-brx.sh for the
# format: a zip with manifest.json, the icon and image.tar in `docker save` format).
#
# Usage: scripts/fetch-brx.sh <project dir> <tag> [platform]
#   e.g. scripts/fetch-brx.sh agent cab1752f linux/amd64
#
# Pulls registry.example.com/brxsys/<name>:<tag> for one platform (linux/amd64 by default;
# needs a `docker login` to the registry) and writes <project>/dist/<name>-<version>-<arch>.brx.
# The manifest and icon come from the checkout, so run it from the commit the tag was built from.
# IMAGE_TAR=<file> uses that `docker save` output of the image instead of pulling (e.g. pulled on
# another machine). REGISTRY_IMAGE overrides the registry path. Needs jq and bsdtar.
set -eu

project=${1:?usage: $0 <project dir> <tag> [platform]}
tag=${2:?usage: $0 <project dir> <tag> [platform]}
platform=${3:-linux/amd64}
registry=${REGISTRY_IMAGE:-registry.example.com/brxsys}
project=$(cd "$project" && pwd)
arch=$(echo "${platform#*/}" | tr / -)

manifest="$project/manifest.json"
name=$(jq -er .name "$manifest")
version=$(jq -er .version "$manifest")
icon=$(jq -er .icon "$manifest")
icon=${icon#./}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

if [ -n "${IMAGE_TAR:-}" ]; then
    cp "$IMAGE_TAR" "$work/image.tar"
else
    ref="$registry/$name:$tag"
    docker pull -q --platform "$platform" "$ref" >/dev/null
    docker save --platform "$platform" -o "$work/image.tar" "$ref"
fi

cp "$manifest" "$work/manifest.json"
mkdir -p "$work/$(dirname "$icon")"
cp "$project/$icon" "$work/$icon"

out="$project/dist/$name-$version-$arch.brx"
mkdir -p "$project/dist"
rm -f "$out"
bsdtar --format zip -cf "$out" -C "$work" manifest.json "$icon" image.tar
echo "built $out"
