#!/usr/bin/env bash
# Verify the generated pergola-bin package without installing it.
#
#   scripts/aur-package-check.sh [VERSION] [TARBALL]
#
# Builds the AUR files with scripts/gen-bin-pkgbuild.sh, builds the package in a
# throw-away directory, and diffs its file list against the paths install.sh
# writes (moved to system locations) plus the docs a package owes. It also
# reads the packaged unit, the autostart entry and the scriptlet, and runs the
# packaged binary's --version.
#
# TARBALL is a release artifact; without one the host release build is
# packaged first. One tarball stands in for both arches: package() builds only
# $CARCH, so the aarch64 checksum is parsed and never fetched.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="${1:-$(awk -F'"' '/^version = /{print $2; exit}' "$ROOT/Cargo.toml")}"
TARBALL="${2:-}"

command -v makepkg >/dev/null || { echo "aur-package-check: makepkg is required (pacman)" >&2; exit 3; }
command -v bsdtar >/dev/null || { echo "aur-package-check: bsdtar is required (libarchive)" >&2; exit 3; }

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

if [ -z "$TARBALL" ]; then
  [ -x "$ROOT/target/release/pergola" ] || {
    echo "aur-package-check: no target/release/pergola; run cargo build --release first" >&2
    exit 1
  }
  "$ROOT/scripts/make-release-artifacts.sh" "$VERSION" x86_64 \
    "$ROOT/target/release/pergola" "$WORK/dist" >/dev/null
  TARBALL="$WORK/dist/pergola-$VERSION-x86_64-linux-gnu.tar.gz"
fi
[ -f "$TARBALL" ] || { echo "aur-package-check: no such tarball: $TARBALL" >&2; exit 1; }
TARBALL="$(cd "$(dirname "$TARBALL")" && pwd)/$(basename "$TARBALL")"

"$ROOT/scripts/gen-bin-pkgbuild.sh" "$VERSION" "$TARBALL" "$TARBALL" "$WORK/aur" >/dev/null
# Every checksum stays real; only the download is skipped.
sed -i "s|^source_x86_64=.*|source_x86_64=(\"file://$TARBALL\")|" "$WORK/aur/PKGBUILD"
( cd "$WORK/aur" && makepkg -f --nodeps --noconfirm --noprogressbar >/dev/null )

PKG="$(find "$WORK/aur" -maxdepth 1 -name "pergola-bin-$VERSION-*.pkg.tar.zst" -print -quit)"
[ -n "$PKG" ] || { echo "aur-package-check: makepkg produced no package" >&2; exit 1; }
mapfile -t GOT < <(bsdtar -tf "$PKG" | grep -v '^\.' | sed '/\/$/d; s|^|/|' | sort)

# install.sh's destinations, moved to system paths, plus the example config
# (pacman must not write $HOME) and the docs/licenses a package owes.
mapfile -t WANT < <(printf '%s\n' \
  /usr/bin/pergola \
  /usr/bin/pergola-health \
  /usr/lib/systemd/user/pergola.service \
  /etc/xdg/autostart/pergola.desktop \
  /usr/share/applications/pergola-actions.desktop \
  /usr/share/licenses/pergola-bin/LICENSE \
  /usr/share/licenses/pergola-bin/NOTICE \
  /usr/share/doc/pergola-bin/config.json \
  /usr/share/doc/pergola-bin/README.md \
  /usr/share/doc/pergola-bin/SETUP.md \
  /usr/share/doc/pergola-bin/FIRST-RUN.md \
  /usr/share/doc/pergola-bin/UX-NOTES.md \
  /usr/share/doc/pergola-bin/HISTORY-LESSONS.md | sort)
if ! diff -u <(printf '%s\n' "${WANT[@]}") <(printf '%s\n' "${GOT[@]}"); then
  echo "aur-package-check: file list differs (left: expected, right: package)" >&2
  exit 1
fi

UNIT="$(bsdtar -xOf "$PKG" usr/lib/systemd/user/pergola.service)"
grep -qx 'ExecStart=/usr/bin/pergola daemon --replace' <<<"$UNIT" || {
  echo "aur-package-check: packaged unit does not start /usr/bin/pergola --replace" >&2
  exit 1
}
if grep -q '^Environment=DISPLAY=' <<<"$UNIT"; then
  echo "aur-package-check: packaged unit hard-codes a display" >&2
  exit 1
fi

AUTOSTART="$(printf '%s\n' "${GOT[@]}" | grep 'autostart/pergola.desktop$')"
grep -qx 'Exec=/usr/bin/pergola daemon' <(bsdtar -xOf "$PKG" "${AUTOSTART#/}") || {
  echo "aur-package-check: autostart entry does not start /usr/bin/pergola" >&2
  exit 1
}

SCRIPTLET="$(bsdtar -xOf "$PKG" .INSTALL)"
grep -q '/usr/share/doc/pergola-bin/config.json' <<<"$SCRIPTLET" || {
  echo "aur-package-check: scriptlet still names the source package" >&2
  exit 1
}

bsdtar -xf "$PKG" -C "$WORK" usr/bin/pergola usr/bin/pergola-health
REPORTED="$("$WORK/usr/bin/pergola" --version | awk '{print $2}')"
[ "$REPORTED" = "$VERSION" ] || {
  echo "aur-package-check: packaged binary reports '$REPORTED', expected '$VERSION'" >&2
  exit 1
}

echo "aur-package-check: $VERSION ok, ${#GOT[@]} files, binary reports $REPORTED"
