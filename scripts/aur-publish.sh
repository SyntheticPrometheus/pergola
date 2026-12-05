#!/usr/bin/env bash
# Publish packaging/aur/pergola-bin to the AUR — or say exactly what blocks it.
#
#   scripts/aur-publish.sh status   # registration, account, key, published package
#   scripts/aur-publish.sh verify   # PKGBUILD checksums + .SRCINFO match the release
#   scripts/aur-publish.sh watch    # exit 1 only when publishing is possible and undone
#   scripts/aur-publish.sh publish  # clone, copy, .SRCINFO, commit, push
#
# The AUR has no API for account creation: registration is a web form, and
# while it is closed the site answers 503 on /account/register. `status` reads
# that page so nobody has to remember which state the world is in (2026-12-05:
# an Anubis proof-of-work was the reported blocker; the real page that day was
# "New account registration is temporarily closed", HTTP 503 + retry-after).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SRC="$ROOT/packaging/aur/pergola-bin"
PKG=pergola-bin
AUR_URL="ssh://aur@aur.archlinux.org/$PKG.git"
REGISTER="https://aur.archlinux.org/account/register"
RPC="https://aur.archlinux.org/rpc/v5/info?arg[]=$PKG"

say() { printf '%s\n' "$*"; }
die() { printf 'aur-publish: %s\n' "$*" >&2; exit 1; }

# 0 = registration open, 1 = closed, 2 = cannot tell (network, or a page shape
# this script does not know). Never guess: an unknown page is not an open door.
registration_state() {
  local code
  code=$(curl -sS -o /tmp/.aur-register.$$ -w '%{http_code}' --max-time 20 "$REGISTER") || {
    say "registration: unreachable (curl failed)"; return 2; }
  if [ "$code" = 200 ]; then say "registration: OPEN (HTTP 200)"; rm -f /tmp/.aur-register.$$
    return 0; fi
  if [ "$code" = 503 ]; then
    say "registration: CLOSED (HTTP 503) — $(grep -o 'temporarily closed' /tmp/.aur-register.$$ | head -1)"
  else
    say "registration: UNKNOWN (HTTP $code)"
  fi
  rm -f /tmp/.aur-register.$$
  return 1
}

published() {
  local n
  n=$(curl -sS --max-time 20 "$RPC" | sed -n 's/.*"resultcount":\([0-9]*\).*/\1/p')
  [ "${n:-0}" != 0 ]
}

account_state() {
  local key="$HOME/.ssh/id_ed25519_aur.pub" user
  user="${AUR_USERNAME:-}"
  say "account: ${user:-no AUR_USERNAME set (AUR identity is the username, not an email)}"
  if [ -f "$key" ]; then say "ssh key: $key"; else
    say "ssh key: absent — generate with: ssh-keygen -t ed25519 -f $key -N ''"
  fi
}

status() {
  registration_state || true
  account_state
  if published; then say "package: $PKG is in the AUR"; else say "package: $PKG is not in the AUR"; fi
}

# watch is the agenda's signal: exit 1 only when there is something a session
# can do and it is not done yet. Closed registration and a published package
# are both "nothing to do".
watch() {
  published && { say "$PKG is published"; return 0; }
  local rc=0
  registration_state || rc=$?
  [ "$rc" = 0 ] || return 0
  die "registration is OPEN and $PKG is not published — run: scripts/aur-publish.sh publish"
}

verify() {
  command -v makepkg >/dev/null || die "makepkg is required"
  local tmp
  tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' RETURN
  cp "$SRC/PKGBUILD" "$SRC/pergola.install" "$tmp/"
  ( cd "$tmp" && makepkg --printsrcinfo ) > "$tmp/.SRCINFO"
  diff -u "$SRC/.SRCINFO" "$tmp/.SRCINFO" || die ".SRCINFO is stale: regenerate with (cd $SRC && makepkg --printsrcinfo > .SRCINFO)"
  # Every sum in the PKGBUILD must be the sum of the artifact the URL names, on
  # both arches: makepkg --verifysource only fetches $CARCH, so the other arch
  # is downloaded here rather than assumed.
  local arch url sum got
  for arch in x86_64 aarch64; do
    url=$(sed -n "s/^source_$arch=(\"\{0,1\}\([^\"]*\)\"\{0,1\})/\1/p" "$SRC/PKGBUILD")
    sum=$(sed -n "s/^sha256sums_$arch=('\{0,1\}\([0-9a-f]*\)'\{0,1\})/\1/p" "$SRC/PKGBUILD")
    [ -n "$url" ] && [ -n "$sum" ] || die "PKGBUILD has no source/sum pair for $arch"
    got=$(curl -sSL --max-time 120 "$url" | sha256sum | cut -d' ' -f1)
    [ "$got" = "$sum" ] || die "$arch checksum mismatch: PKGBUILD $sum, release $got"
  done
  say "verify: .SRCINFO current, x86_64 + aarch64 checksums match the v<version> release"
}

publish() {
  local version dir
  version=$(sed -n 's/^pkgver=//p' "$SRC/PKGBUILD")
  publish_precheck "$version"
  [ -n "${AUR_USERNAME:-}" ] || die "set AUR_USERNAME to the AUR account name"
  [ -f "$HOME/.ssh/id_ed25519_aur" ] || die "no ~/.ssh/id_ed25519_aur key; add its .pub to https://aur.archlinux.org/account"
  dir="$(mktemp -d)/$PKG"
  git clone "$AUR_URL" "$dir"
  cp "$SRC/PKGBUILD" "$SRC/pergola.install" "$dir/"
  ( cd "$dir" && makepkg --printsrcinfo > .SRCINFO )
  ( cd "$dir" && git add PKGBUILD pergola.install .SRCINFO \
      && git commit -m "pergola-bin $version" \
      && git push origin master )
  say "published: https://aur.archlinux.org/packages/$PKG ($version)"
}

publish_precheck() {
  verify
  published && return 0
  local rc=0; registration_state || rc=$?
  [ "$rc" = 0 ] || die "registration is not open (state above); nothing to do"
}

case "${1:-status}" in
  status)  status ;;
  verify)  verify ;;
  watch)   watch ;;
  publish) publish ;;
  *) die "usage: $0 {status|verify|watch|publish}" ;;
esac
