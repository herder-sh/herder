#!/bin/sh
# Builds herder's signed package repositories from package.sh's packages, each with its own
# distro's tools in a container (docker):
#   linux/packaging/repo/build-repo.sh PACKAGES KEY OUT
# PACKAGES holds the .deb, .rpm and .pkg.tar.zst files of one version; KEY is the armored
# OpenPGP private key that signs them. OUT gets the tree served at https://herder.sh/pkgs:
#   herder.asc                      the public key
#   arch/{x86_64,aarch64}/          pacman repo [herder]: herder.db (signed), packages + .sig
#   apt/dists/stable/               apt suite: InRelease, Release(.gpg), main/binary-*/Packages
#   apt/pool/main/                  the .deb files
#   rpm/herder.repo                 the dnf repo file
#   rpm/{x86_64,aarch64}/           rpm repo: signed rpms, repodata/repomd.xml(.asc)
set -eu

if [ "$1" != --step ]; then
  packages=$(cd "$1" && pwd)
  key=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
  mkdir -p "$3"
  out=$(cd "$3" && pwd)
  here=$(cd "$(dirname "$0")" && pwd)

  # Runs this script's own STEP inside IMAGE, with the packages, key and output mounted.
  in_container() {
    image=$1
    step=$2
    docker run --rm -e HOST_UID="$(id -u)" -e HOST_GID="$(id -g)" \
      -v "$here:/repo:ro" -v "$packages:/packages:ro" -v "$key:/key.asc:ro" -v "$out:/out" \
      "$image" sh /repo/build-repo.sh --step "$step"
  }

  in_container archlinux:latest arch
  in_container debian:13 apt
  in_container fedora:42 rpm
  find "$out" -type f | sort
  exit 0
fi

# From here on, inside the container.
step=$2
export GNUPGHOME=/tmp/gnupg
mkdir -m700 -p "$GNUPGHOME"

import_key() {
  gpg --batch --quiet --import /key.asc
  fpr=$(gpg --batch --with-colons --list-secret-keys | awk -F: '$1 == "fpr" { print $10; exit }')
  # Every step writes the same public key; the site serves it as herder.asc.
  gpg --batch --armor --export "$fpr" > /out/herder.asc
}

case "$step" in
  arch)
    pacman -Sy --noconfirm --needed gnupg >/dev/null
    import_key
    for arch in x86_64 aarch64; do
      ls /packages/herder-*-"$arch".pkg.tar.zst >/dev/null 2>&1 || continue
      dir=/out/arch/$arch
      mkdir -p "$dir"
      cp /packages/herder-*-"$arch".pkg.tar.zst "$dir/"
      for pkg in "$dir"/*.pkg.tar.zst; do
        gpg --batch --yes --detach-sign --local-user "$fpr" "$pkg"
      done
      repo-add --verify --sign --key "$fpr" "$dir/herder.db.tar.gz" "$dir"/*.pkg.tar.zst
      # repo-add links herder.db to herder.db.tar.gz; the site needs plain files.
      for link in herder.db herder.db.sig herder.files herder.files.sig; do
        cp --remove-destination "$(readlink -f "$dir/$link")" "$dir/$link"
      done
    done
    ;;

  apt)
    apt-get update -qq && apt-get install -qq -y apt-utils gnupg >/dev/null
    import_key
    cd /out/apt 2>/dev/null || { mkdir -p /out/apt && cd /out/apt; }
    mkdir -p pool/main
    cp /packages/*.deb pool/main/
    for arch in amd64 arm64; do
      mkdir -p "dists/stable/main/binary-$arch"
      apt-ftparchive --arch "$arch" packages pool > "dists/stable/main/binary-$arch/Packages"
      gzip -9kf "dists/stable/main/binary-$arch/Packages"
    done
    apt-ftparchive \
      -o APT::FTPArchive::Release::Origin=herder \
      -o APT::FTPArchive::Release::Label=herder \
      -o APT::FTPArchive::Release::Suite=stable \
      -o APT::FTPArchive::Release::Codename=stable \
      -o APT::FTPArchive::Release::Architectures="amd64 arm64" \
      -o APT::FTPArchive::Release::Components=main \
      -o APT::FTPArchive::Release::Description="herder packages" \
      release dists/stable > Release
    mv Release dists/stable/Release
    gpg --batch --yes --local-user "$fpr" --clearsign -o dists/stable/InRelease dists/stable/Release
    gpg --batch --yes --local-user "$fpr" --armor --detach-sign -o dists/stable/Release.gpg \
      dists/stable/Release
    ;;

  rpm)
    dnf install -q -y rpm-sign createrepo_c gnupg2 >/dev/null
    import_key
    for arch in x86_64 aarch64; do
      ls /packages/herder-*."$arch".rpm >/dev/null 2>&1 || continue
      dir=/out/rpm/$arch
      mkdir -p "$dir"
      cp /packages/herder-*."$arch".rpm "$dir/"
      rpmsign --define "_gpg_name $fpr" --addsign "$dir"/*.rpm
      gpg --batch --armor --export "$fpr" > /tmp/herder.asc
      rpmkeys --import /tmp/herder.asc
      rpmkeys --checksig "$dir"/*.rpm
      createrepo_c --quiet "$dir"
      gpg --batch --yes --local-user "$fpr" --armor --detach-sign "$dir/repodata/repomd.xml"
    done
    cp /repo/herder.repo /out/rpm/herder.repo
    ;;
esac

# Files written in the container belong to root; hand them back to whoever ran the script.
chown -R "$HOST_UID:$HOST_GID" /out
