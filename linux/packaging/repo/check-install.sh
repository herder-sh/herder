#!/bin/sh
# Installs `herder` from a built repo in a fresh distro container (docker), the documented
# way, and checks it runs; then checks that a tampered package and tampered repo metadata are
# both refused.
#   linux/packaging/repo/check-install.sh IMAGE REPO VERSION
# IMAGE is archlinux:latest, debian:13, ubuntu:24.04 or fedora:42 (or a newer one of each);
# REPO is build-repo.sh's output. The container runs on this machine's architecture.
set -eu

image=$1
repo=$(cd "$2" && pwd)
version=$3
work=$(mktemp -d)
servers=
trap 'kill $servers 2>/dev/null || true; rm -rf "$work"' EXIT

case "$image" in
  archlinux*) distro=arch ;;
  debian* | ubuntu*) distro=apt ;;
  fedora*) distro=rpm ;;
  *) echo "unknown image $image" >&2; exit 1 ;;
esac

# The fingerprint of an armored public key.
fingerprint() {
  gpg --show-keys --with-colons "$1" | awk -F: '$1 == "fpr" { print $10; exit }'
}

# The once-setup, exactly as herder.sh, README.md and linux/packaging/repo/README.md give it.
case "$distro" in
  arch)
    setup=$(cat <<'EOF'
curl -fsSL https://herder.sh/pkgs/herder.asc | sudo pacman-key --add -
sudo pacman-key --lsign-key E7C0EBCD984AB65B10F775CD775A00BEC60EFF39
printf '\n[herder]\nSigLevel = Required\nServer = https://herder.sh/pkgs/arch/$arch\n' | sudo tee -a /etc/pacman.conf
sudo pacman -Syu herder
EOF
)
    # The image ships without a keyring; a real install has one.
    prepare='pacman-key --init >/dev/null 2>&1 && pacman-key --populate archlinux >/dev/null 2>&1'
    noninteractive='s/pacman -Syu/pacman -Syu --noconfirm/'
    ;;
  apt)
    setup=$(cat <<'EOF'
sudo curl -fsSLo /etc/apt/keyrings/herder.asc https://herder.sh/pkgs/herder.asc
echo 'deb [signed-by=/etc/apt/keyrings/herder.asc] https://herder.sh/pkgs/apt stable main' | sudo tee /etc/apt/sources.list.d/herder.list
sudo apt update && sudo apt install herder
EOF
)
    prepare='apt-get update -qq && apt-get install -qq -y curl >/dev/null'
    noninteractive='s/apt install/apt-get install -y/'
    ;;
  rpm)
    setup=$(cat <<'EOF'
sudo curl -fsSLo /etc/yum.repos.d/herder.repo https://herder.sh/pkgs/rpm/herder.repo
sudo dnf install herder
EOF
)
    prepare='true'
    noninteractive='s/dnf install/dnf install -y/'
    ;;
esac

# A PR from Dependabot or a fork gets no secrets, so a throwaway key signs its repo, which the
# published fingerprint in the setup doesn't match: trust the repo's own key instead.
# packages.yml has by then refused any other repo that isn't signed with herder's key.
here=$(cd "$(dirname "$0")" && pwd)
if ! cmp -s "$repo/herder.asc" "$here/herder.asc"; then
  published=$(fingerprint "$here/herder.asc")
  own=$(fingerprint "$repo/herder.asc")
  echo "=== the repo is signed with $own, not herder's key"
  setup=$(printf '%s\n' "$setup" | sed "s/$published/$own/")
fi

# Serves a copy of the repo at BASE, with herder.repo pointing there instead of herder.sh, and
# runs the setup in a fresh container. TAMPER corrupts one file of the copy first.
port=8700
run() {
  tamper=$1
  port=$((port + 1))
  served=$work/served-$port
  cp -r "$repo" "$served"
  base=http://127.0.0.1:$port
  sed -i "s#https://herder.sh/pkgs#$base#" "$served/rpm/herder.repo"
  if [ -n "$tamper" ]; then
    file=$(cd "$served" && eval "ls $tamper" | head -n 1)
    size=$(wc -c < "$served/$file")
    # Flips one byte in the middle; the size stays the same.
    byte=$(dd if="$served/$file" bs=1 skip=$((size / 2)) count=1 2>/dev/null | od -An -tu1 | tr -d ' ')
    printf "\\$(printf '%03o' $(((byte + 1) % 256)))" |
      dd of="$served/$file" bs=1 seek=$((size / 2)) conv=notrunc 2>/dev/null
    echo "== tampered with $file"
  fi
  python3 -m http.server "$port" --bind 127.0.0.1 --directory "$served" >/dev/null 2>&1 &
  servers="$servers $!"
  sleep 1
  commands=$(printf '%s\n' "$setup" | sed -e "s#https://herder.sh/pkgs#$base#g" -e "$noninteractive")
  docker run --rm --network host -e VERSION="$version" -e DEBIAN_FRONTEND=noninteractive \
    "$image" bash -c "
    set -e
    sudo() { \"\$@\"; }
    $prepare
    echo '== once-setup'
    set -x
    $commands
    set +x
    echo '== herder --version'
    herder --version
    test \"\$(herder --version)\" = \"herder \$VERSION\"
    echo '== installed files'
    command -v herder herder-gtk
    ls /usr/share/applications/sh.herder.Herder.desktop /usr/share/metainfo/sh.herder.Herder.metainfo.xml \
      /usr/share/icons/hicolor/scalable/apps/sh.herder.Herder.svg
    case $distro in
      rpm) rpm -qi herder | grep -E '^(Version|Release|Signature)' ;;
      apt) apt-cache policy herder ;;
      arch) pacman -Qi herder | grep -E '^(Version|Depends On|Validated By)' ;;
    esac
    echo '== an upgrade restarts the user services that run /usr/bin/herder'
    # A stand-in systemd: ann's herder.service runs /usr/bin/herder, her herder-hub.service
    # the install script's binary, and herder-vault.service is not there.
    # rpm runs scriptlets with its own PATH, so the stand-ins replace the real tools in /usr/bin.
    mkdir -p /run/systemd/system
    for tool in loginctl systemctl; do
      [ ! -e /usr/bin/\$tool ] || mv /usr/bin/\$tool /usr/bin/\$tool.real
    done
    printf '%s\\n' '#!/bin/sh' 'echo \"1000 ann no active\"' > /usr/bin/loginctl
    cat > /usr/bin/systemctl <<'FAKE'
#!/bin/sh
echo \"\$*\" >> /tmp/systemctl.log
case \"\$*\" in
  *'show -P ExecStart herder.service') echo '{ path=/usr/bin/herder ; argv[]=/usr/bin/herder daemon ; }' ;;
  *'show -P ExecStart herder-hub.service') echo '{ path=/home/ann/.local/bin/herder ; argv[]=/home/ann/.local/bin/herder daemon --hub ; }' ;;
esac
FAKE
    chmod +x /usr/bin/loginctl /usr/bin/systemctl
    case $distro in
      arch) pacman -S --noconfirm herder ;;
      apt) apt-get install -y --reinstall herder ;;
      rpm) dnf reinstall -y herder ;;
    esac
    cat /tmp/systemctl.log
    grep -qx -- '--user -M ann@ try-restart --no-block herder.service' /tmp/systemctl.log
    if grep -q 'try-restart.*herder-hub' /tmp/systemctl.log; then
      echo 'restarted a herder-hub.service that runs another herder'
      exit 1
    fi
    rm -r /run/systemd/system
    for tool in loginctl systemctl; do
      rm /usr/bin/\$tool
      [ ! -e /usr/bin/\$tool.real ] || mv /usr/bin/\$tool.real /usr/bin/\$tool
    done
    echo '== herder-gtk under the broadway backend'
    command -v gtk4-broadwayd >/dev/null || case $distro in
      apt) apt-get install -qq -y libgtk-4-bin >/dev/null ;;
      rpm) dnf install -q -y /usr/bin/gtk4-broadwayd >/dev/null ;;
    esac
    gtk4-broadwayd :5 >/dev/null 2>&1 &
    sleep 1
    status=0
    GDK_BACKEND=broadway BROADWAY_DISPLAY=:5 timeout 5 herder-gtk --demo || status=\$?
    test \$status = 124 || { echo \"herder-gtk exited with \$status before 5 s\"; exit 1; }
    echo 'herder-gtk ran for 5 s'
  "
}

case "$distro" in
  arch)
    package='arch/$(uname -m)/herder-*.pkg.tar.zst'
    metadata='arch/$(uname -m)/herder.db'
    ;;
  apt)
    package='apt/pool/main/herder_*_$(dpkg --print-architecture 2>/dev/null || uname -m | sed "s/x86_64/amd64/;s/aarch64/arm64/").deb'
    metadata='apt/dists/stable/InRelease'
    ;;
  rpm)
    package='rpm/$(uname -m)/herder-*.rpm'
    metadata='rpm/$(uname -m)/repodata/repomd.xml'
    ;;
esac

echo "=== $image: install from the signed repo"
run ''
echo "=== $image: install passed"

for tamper in "$package" "$metadata"; do
  echo "=== $image: a tampered file must be refused"
  if run "$tamper" > "$work/log" 2>&1; then
    cat "$work/log"
    echo "=== $image: FAILED, the tampered repo installed"
    exit 1
  fi
  # The refusal must come from a signature or checksum check, not some other failure.
  grep -E '^== tampered|BADSIG|[Ss]ignature|Hash Sum|[Ii]nvalid|corrupt|[Mm]ismatch|checksum' \
    "$work/log" | tee "$work/refusal" | head -n 12
  if [ "$(wc -l < "$work/refusal")" -lt 2 ]; then
    cat "$work/log"
    echo "=== $image: FAILED, but not on a signature or checksum check"
    exit 1
  fi
  echo "=== $image: refused, as it should be"
done
echo "=== $image: all checks passed"
