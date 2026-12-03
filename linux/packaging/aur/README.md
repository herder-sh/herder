# AUR package

`herder` on the [AUR](https://aur.archlinux.org/packages/herder) builds herder from a release
tag's source tarball and installs all of it:

- `/usr/bin/herder`: the CLI, the daemon and the TUI;
- `/usr/bin/herder-gtk`: the Linux app, with its desktop entry, icon and AppStream metadata;
- the licence.

It provides and conflicts with `herder-gtk`, so the app never comes from two packages.

`PKGBUILD` and `.SRCINFO` here are the source of truth. On each `v*` tag (not prereleases) the
`aur` job of `.github/workflows/release.yml`, after the GitHub Release is published, sets
`pkgver` to the tag and `pkgrel=1`, updates the tarball's checksum and regenerates `.SRCINFO`
in an Arch container, then pushes both to `ssh://aur@aur.archlinux.org/herder.git`. Without
the `AUR_SSH_PRIVATE_KEY` secret (forks) the job only leaves a notice; with it, a failed clone
or push fails the job. The copies here keep the version they were last edited at; change them
here, not on the AUR.

## Install

```sh
yay -S herder            # or: paru -S herder
herder service install   # run the daemon now and at every boot
```

On Omarchy: menu → Install → AUR → `herder`. Then open herder from the launcher, or run
`herder-gtk` (`herder-gtk --demo` opens the demo fleet).

Update with the package manager (`yay -Syu`), then `herder service restart` so the daemon runs
the new binary. `herder update` refuses to replace a binary under `/usr`, and the apps' update
button does too. If `~/.local/bin/herder` from the install script is still there,
`herder doctor` warns which of the two `herder` runs; remove it and rerun
`herder service install` so the service runs `/usr/bin/herder`.

A source build has no crash reporting or usage measurements: their keys exist only in the
release workflow.

## Build it locally

```sh
cd linux/packaging/aur
makepkg -si              # builds, runs the app's tests under the broadway backend, installs
namcap PKGBUILD herder-*.pkg.tar.zst
```

To try an untagged checkout, point `source` at a local tarball
(`git archive --prefix=herder-$pkgver/ -o herder-$pkgver.tar.gz HEAD`) and run `updpkgsums`;
don't commit that.

## One-time setup (owner)

1. Create an account at <https://aur.archlinux.org/register> (the package's maintainer).
2. Make a key for publishing only, without a passphrase:
   `ssh-keygen -t ed25519 -C herder-aur -f ~/.ssh/aur_herder -N ''`.
   Add the public half (`~/.ssh/aur_herder.pub`) under My Account → SSH Public Key.
3. Give the release workflow the key: in github.com/herder-sh/herder → Settings → Secrets and
   variables → Actions → New repository secret, name `AUR_SSH_PRIVATE_KEY`, value the whole
   private key file (`cat ~/.ssh/aur_herder`). Or:
   `gh secret set AUR_SSH_PRIVATE_KEY -R herder-sh/herder < ~/.ssh/aur_herder`.

The next tag's `update the AUR package` job creates the package: pushing to an AUR repo that
doesn't exist yet creates it. To publish before then, from an Arch machine with the key:

```sh
cat >> ~/.ssh/config <<'EOF'
Host aur.archlinux.org
  IdentityFile ~/.ssh/aur_herder
  User aur
EOF
d=$(mktemp -d)
git -c init.defaultBranch=master clone ssh://aur@aur.archlinux.org/herder.git "$d"
cp linux/packaging/aur/PKGBUILD linux/packaging/aur/.SRCINFO "$d/"
git -C "$d" add PKGBUILD .SRCINFO
git -C "$d" commit -m "Add herder 0.27.2"
git -C "$d" push origin master
```

The AUR only takes the `master` branch. Check <https://aur.archlinux.org/packages/herder>
shows it.
