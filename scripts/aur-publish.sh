#!/usr/bin/env bash
# Publish packaging/aur/pergola-bin to the AUR — or say exactly what blocks it.
#
#   scripts/aur-publish.sh status   # registration page, account, key, published package
#   scripts/aur-publish.sh verify   # PKGBUILD checksums + .SRCINFO match the release
#   scripts/aur-publish.sh watch    # exit 1 only when an announcement says publishing is possible
#   scripts/aur-publish.sh plan     # the ordered runbook from "no account" to a pushed package
#   scripts/aur-publish.sh publish  # clone, copy, .SRCINFO, commit, push
#
# The AUR has no API for account creation: registration is a web form, and
# while it is closed the site answers 503 on /account/register with "no manual
# queue" and an explicit request not to retry that page. So `status` probes it
# once (an on-demand question), and `watch` — which runs daily from the agenda —
# reads the channel the page itself names instead: the Arch news feed, where
# the reopening is announced (aur-general carries the same notice).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SRC="$ROOT/packaging/aur/pergola-bin"
PKG=pergola-bin
AUR_URL="ssh://aur@aur.archlinux.org/$PKG.git"
REGISTER="https://aur.archlinux.org/account/register"
# AUR_RPC and AUR_WATCH_NEWS exist so scripts/aur-publish-state.sh can pin the
# two readings `watch` makes with fixtures instead of today's network.
RPC="${AUR_RPC:-https://aur.archlinux.org/rpc/v5/info?arg[]=$PKG}"

# AUR_USERNAME usually lives in ~/.config/aur/publish.env, so the one command
# that publishes does not depend on which shell a session happens to have.
[ -f "$HOME/.config/aur/publish.env" ] && . "$HOME/.config/aur/publish.env"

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
# can do and it is not done yet. A published package is "nothing to do", and so
# is a closed registration. AUR_WATCH_NEWS=<file> reads a saved feed instead of
# the network, which is how tests/aur-publish-state.sh feeds it fixtures.
news_signal() {
  local src="${AUR_WATCH_NEWS:-}" rc=0
  if [ -z "$src" ]; then
    src=$(mktemp)
    curl -sS --max-time 20 https://archlinux.org/feeds/news/ -o "$src" || rc=$?
    if [ "$rc" != 0 ]; then rm -f "$src"; return 2; fi
  fi
  python3 - "$src" <<'PY'
import re, sys, html
feed = open(sys.argv[1], encoding='utf-8', errors='replace').read()
items = re.findall(r'<item>(.*?)</item>', feed, re.S)
if not items:
    sys.exit(2)
for item in items:
    text = html.unescape(re.sub(r'<[^>]+>', ' ', item))
    text = re.sub(r'\s+', ' ', text)
    if re.search(r'registration', text, re.I) and re.search(
            r'\b(re-?open|resum|now open|accepting (new )?accounts|sign-?ups? (are|is) open)',
            text, re.I):
        print('announcement: ' + text.strip()[:300])
        sys.exit(0)
sys.exit(1)
PY
  rc=$?
  [ -n "${AUR_WATCH_NEWS:-}" ] || rm -f "$src"
  if [ "$rc" = 2 ]; then say "news: unreadable or empty"; return 2; fi
  [ "$rc" = 0 ] || say "news: no registration announcement yet (register page not probed)"
  return "$rc"
}

watch() {
  published && { say "$PKG is published"; return 0; }
  local rc=0
  news_signal || rc=$?
  case "$rc" in
    0) die "registration is announced OPEN and $PKG is not published — run: $0 plan, then $0 publish" ;;
  esac
  return 0
}

# plan is the missing half: what is left is an account, and the two steps that
# need a person (a form and an email link) are the only ones a session cannot
# do alone, so name them in order with the state of each dependency.
plan() {
  local user="${AUR_USERNAME:-}" pass_path="aur/aur.archlinux.org"
  say "1. register:  https://aur.archlinux.org/account/register (Anubis proof-of-work behind the form)"
  say "   username:  ${user:-<AUR_USERNAME unset>}   (AUR identity is the username, not an email)"
  if command -v pass >/dev/null 2>&1 && pass show "$pass_path" >/dev/null 2>&1; then
    say "   password:  pass $pass_path (generated; never in a repo, a log or a chat)"
  else
    say "   password:  absent — pi-secret new $pass_path --user <username> --url https://aur.archlinux.org"
  fi
  say "2. confirm the account from the AUR mail (bin/pi-mail inbox)"
  say "3. account > SSH public key: $HOME/.ssh/id_ed25519_aur.pub"
  say "4. export AUR_USERNAME=<username> in the shell that publishes"
  say "5. $0 verify && $0 publish"
  say "blocked today? $0 status"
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
  plan)    plan ;;
  publish) publish ;;
  *) die "usage: $0 {status|verify|watch|plan|publish}" ;;
esac
