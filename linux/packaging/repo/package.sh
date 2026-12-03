#!/bin/sh
# Builds the `herder` package for one architecture in each format (deb, rpm, pacman) with
# nfpm, from the release's static herder binary and a herder-gtk built on Ubuntu 24.04.
#   linux/packaging/repo/package.sh VERSION ARCH HERDER HERDER_GTK DATA OUT
# ARCH is x86_64 or aarch64. DATA holds LICENSE and linux/data's desktop entry, icon and
# metainfo (with the version's release added), from the same source as herder-gtk. The
# packages land in OUT, unsigned: build-repo.sh signs them.
set -eu

version=$1
arch=$2
herder=$3
gtk=$4
data=$5
out=$6
here=$(cd "$(dirname "$0")" && pwd)

case "$arch" in
  x86_64) goarch=amd64 ;;
  aarch64) goarch=arm64 ;;
  *) echo "unknown architecture $arch" >&2; exit 1 ;;
esac

dist=$(mktemp -d)
trap 'rm -r "$dist"' EXIT
install -m755 "$herder" "$dist/herder"
install -m755 "$gtk" "$dist/herder-gtk"
install -m644 "$data/LICENSE" "$data/sh.herder.Herder.desktop" "$data/sh.herder.Herder.svg" \
  "$data/sh.herder.Herder.metainfo.xml" "$dist/"

# A foreign architecture's binary can't run here; the install checks run it.
if [ "$(uname -m)" = "$arch" ] && [ "$("$dist/herder" --version)" != "herder $version" ]; then
  echo "$herder is not herder $version" >&2
  exit 1
fi

mkdir -p "$out"
out=$(cd "$out" && pwd)
cd "$dist"
for packager in deb rpm archlinux; do
  VERSION=$version ARCH=$goarch nfpm package --config "$here/nfpm.yaml" --packager "$packager" --target "$out/"
done
ls -l "$out"
