# herder's package repos

One package, `herder`, in three formats, served from herder's own signed repos at
<https://herder.sh/pkgs>:

| Repo                       | Distros                           | Updates with                                    |
| -------------------------- | --------------------------------- | ----------------------------------------------- |
| pacman `[herder]`, `arch/` | Arch, Omarchy                     | `sudo pacman -Syu`, `omarchy update` on Omarchy |
| apt `stable main`, `apt/`  | Debian 13, Ubuntu 24.04 and newer | `sudo apt upgrade`                              |
| rpm `herder.repo`, `rpm/`  | Fedora 42 and newer               | `sudo dnf upgrade`                              |

The once-setup for each is in the [README](../../../README.md#from-your-distros-package-manager)
and on herder.sh; `check-install.sh` runs exactly those commands.

## What the package holds

- `/usr/bin/herder`: the release's static musl binary (CLI, daemon, TUI), byte for byte the
  one in the GitHub Release.
- `/usr/bin/herder-gtk`: the Linux app, built on Ubuntu 24.04 against gtk 4.14 and
  libadwaita 1.5 (the crate needs gtk >= 4.12, libadwaita >= 1.5).
- The desktop entry, icon and AppStream metainfo from `linux/data`, and the licence.
- `/usr/lib/herder/restart-services` (`../restart-services.sh`), which the package's
  post-install and post-upgrade hook runs: for each user whose systemd user manager runs, it
  try-restarts `herder.service`, `herder-hub.service` and the legacy `herder-vault.service`
  when the unit runs `/usr/bin/herder`, so the services run the new version. Sessions run in
  their own scopes and keep running. It never fails the transaction, and only prints the
  command when the package manager runs inside the unit it would restart.

Depends on gtk4 >= 4.12, libadwaita >= 1.5 and git, and on Debian and Ubuntu GStreamer's base
plugins, which the other distros' gtk4 brings. On x86_64 and aarch64. Older LTS releases are
left out because they ship older GTK: Debian 12 has gtk 4.8 and libadwaita 1.2, Ubuntu
22.04 gtk 4.6 and libadwaita 1.1. Ubuntu 24.04 (gtk 4.14, libadwaita 1.5.0, glibc 2.39) is the
oldest release the package runs on, which is why herder-gtk is built there: its glibc is the
oldest of the supported releases, and everything newer runs the same binary.

## How a release publishes them

`.github/workflows/packages.yml`, called by `release.yml` on a `v*` tag:

1. **gtk**: builds `herder-gtk` on `ubuntu-24.04` and `ubuntu-24.04-arm`.
2. **repo**: `package.sh` builds the deb, rpm and pacman packages with
   [nfpm](https://nfpm.goreleaser.com) (`nfpm.yaml`) from the run's musl binaries and those
   herder-gtk builds; `build-repo.sh` signs them and builds the repos, each with its own
   distro's tools in that distro's container (`repo-add` on Arch, `apt-ftparchive` on Debian,
   `rpmsign` and `createrepo_c` on Fedora).
3. **check**: `check-install.sh` installs from the repo in fresh `archlinux`, `debian:13`,
   `ubuntu:24.04` and `fedora:42` containers (Debian, Ubuntu and Fedora on aarch64 too; Arch
   has no aarch64 image), runs `herder --version` and `herder-gtk --demo` under the broadway
   backend, then checks that a package and the repo metadata are each refused once a byte of
   them is changed.
4. Once every check passes, `release.yml` dispatches the `pages` workflow with its run, which
   unpacks that run's tree into `/pkgs` beside the site, without waiting for the Mac app. The
   tree is also attached to the GitHub Release as `herder-pkgs-VERSION.tar`; every later pages
   deploy, including the one `release.yml` dispatches once the release is out, unpacks the
   newest release's tree. The tree carries a build attestation, which pages verifies before it
   unpacks it (`scripts/release-asset.py`).

The repos live in the releases, not in git or in a previous Pages deploy, so any site deploy
rebuilds `/pkgs` as it was, and Pages holds one version's packages (about 140 MB of the 1 GB
limit). A prerelease never reaches the repos: pages takes the newest non-prerelease that has
a tree. If a release's packages fail, the release still goes out, and the repos keep the
previous version.

To publish the repos of a release that went out without them, for example after a mirror was
down, run the workflow on its tag:

```sh
gh workflow run packages.yml -R herder-sh/herder --ref v0.33.0
```

It builds from the tag's source and packaging, uses the release's own musl binaries and runs
the same checks. The release does not change: pages serves the tree from that run, and later
deploys find it there for the 90 days GitHub keeps it. If the packaging itself needs a fix,
make a new release.

## The signing key

`herder.asc` here (served as <https://herder.sh/pkgs/herder.asc>) is the public half:

```
pub   ed25519 2026-12-03 [SC]
      E7C0EBCD984AB65B10F775CD775A00BEC60EFF39
uid   herder packages <packages@herder.sh>
```

It doesn't expire, so users never have to refresh it. It signs the pacman packages and
database, the apt suite's `InRelease` and `Release.gpg`, the rpms and the rpm repo's
`repomd.xml`. The private key is the repository secret `PACKAGES_GPG_PRIVATE_KEY` (armored,
no passphrase); the workflow refuses to publish a repo whose key isn't this one. A PR from a
fork, without the secret, signs with a throwaway key so the checks still run.

To replace the key (if it leaks or is lost): make a new one with
`gpg --quick-gen-key 'herder packages <packages@herder.sh>' ed25519 sign never`, set the
secret to `gpg --armor --export-secret-keys`, replace `herder.asc` and the fingerprint in
`packages.yml`, `check-install.sh`, the README and `site/index.html`, and tell users to
re-import the key (re-run the setup's key lines).

## Build it locally

Needs docker and nfpm. With `herder` and `herder-gtk` binaries and a key:

```sh
d=$(mktemp -d)
mkdir "$d/data"
cp LICENSE linux/data/sh.herder.Herder.desktop linux/data/sh.herder.Herder.metainfo.xml \
  linux/data/icons/hicolor/scalable/apps/sh.herder.Herder.svg "$d/data/"
linux/packaging/repo/package.sh 0.27.2 x86_64 path/to/herder path/to/herder-gtk "$d/data" "$d/packages"
linux/packaging/repo/build-repo.sh "$d/packages" key.asc "$d/repo"
linux/packaging/repo/check-install.sh debian:13 "$d/repo" 0.27.2
```
