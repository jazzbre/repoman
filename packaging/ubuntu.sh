#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p .temp
export TMPDIR="$PWD/.temp"
target=$(realpath -m "${CARGO_TARGET_DIR:-target}")
if [[ ${1:-} != --stage ]]; then
    cargo build --locked --release
    exec fakeroot -- bash packaging/ubuntu.sh --stage
fi
version=$(awk -F '"' '/^version = /{print $2; exit}' Cargo.toml)
arch=$(dpkg --print-architecture)
package="$target/repoman_${version}_${arch}.deb"
stage=$(mktemp -d "$TMPDIR/ubuntu.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
install -Dm755 "$target/release/repoman" "$stage/pkg/usr/bin/repoman"
install -Dm644 packaging/com.ambits.RepoMan.desktop "$stage/pkg/usr/share/applications/com.ambits.RepoMan.desktop"
desktop-file-validate "$stage/pkg/usr/share/applications/com.ambits.RepoMan.desktop"
ffmpeg -loglevel error -i src/ui/repoman.ico -map 0:v:8 -frames:v 1 "$stage/icon.png"
install -Dm644 "$stage/icon.png" "$stage/pkg/usr/share/icons/hicolor/256x256/apps/com.ambits.RepoMan.png"
cd "$stage"
mkdir -p debian pkg/DEBIAN
echo "Source: repoman" > debian/control
libs=$(dpkg-shlibdeps -O pkg/usr/bin/repoman | sed -n 's/^shlibs:Depends=//p')
test -n "$libs"
cat > pkg/DEBIAN/control <<EOF
Package: repoman
Version: $version
Architecture: $arch
Section: vcs
Priority: optional
Maintainer: repoman contributors <jazzbre@users.noreply.github.com>
Depends: $libs, git, subversion, openssh-client, libsecret-tools
Recommends: gnome-keyring
Description: Desktop client for Git and Subversion
 Manage local repositories, inspect changes and browse history in GTK4.
EOF
find pkg -type d -exec chmod 755 {} +
find pkg -type f ! -path pkg/usr/bin/repoman -exec chmod 644 {} +
chmod 755 pkg/usr/bin/repoman
dpkg-deb --build --root-owner-group pkg "$package"
