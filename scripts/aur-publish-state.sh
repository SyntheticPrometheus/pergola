#!/usr/bin/env bash
# Pin the one decision scripts/aur-publish.sh watch makes unattended: is there
# something to do about the AUR? It reads the Arch news feed, not
# /account/register (the closed page says not to retry it), so the parse is the
# whole signal — a mistaken match either wakes a session for nothing or hides a
# real opening. Fixtures, no network. Exit 0 = every case below behaves.
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PUB="$ROOT/scripts/aur-publish.sh"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

fail=0
expect() { # <name> <expected-exit> <feed-file> [rpc-file]
  local name="$1" want="$2" feed="$3" rpc="${4:-$tmp/absent.json}" got=0
  AUR_WATCH_NEWS="$feed" AUR_RPC="file://$rpc" "$PUB" watch >/dev/null 2>&1 || got=$?
  if [ "$got" = "$want" ]; then
    echo "ok   $name (exit $got)"
  else
    echo "FAIL $name: expected exit $want, got $got" >&2
    fail=1
  fi
}

item() { # <title> <description>
  printf '<item><title>%s</title><link>https://archlinux.org/news/x</link><description>%s</description></item>\n' "$1" "$2"
}
feed() { # <file> then items on stdin
  local f="$1"
  { echo '<?xml version="1.0" encoding="utf-8"?><rss version="2.0"><channel><title>Arch Linux: Recent news updates</title>'
    cat
    echo '</channel></rss>'; } > "$f"
}

echo '{"resultcount":0,"results":[]}' > "$tmp/absent.json"
echo '{"resultcount":1,"results":[{"Name":"pergola-bin"}]}' > "$tmp/present.json"

{ item 'Update to php' 'Upgrade php now.'
  item 'Active AUR malicious packages incident' 'New account registration is temporarily closed.'; } | feed "$tmp/closed.xml"
expect "a closed-registration incident is not an opening" 0 "$tmp/closed.xml"

{ item 'Update to php' 'Upgrade php now.'
  item 'AUR registration reopened' 'New account registration on the AUR is open again; sign-ups are open now.'; } | feed "$tmp/open.xml"
expect "a reopening announcement is the signal" 1 "$tmp/open.xml"

item 'Registration maintenance' 'Registration maintenance is complete; nothing changed.' | feed "$tmp/quiet.xml"
expect "an item that merely says 'registration' is not an opening" 0 "$tmp/quiet.xml"

: > "$tmp/empty.xml"
expect "an unreadable feed is not an opening" 0 "$tmp/empty.xml"

expect "an announcement plus a published package is nothing to do" 0 "$tmp/open.xml" "$tmp/present.json"

rm -f "$tmp/absent.json"
echo 'not json' > "$tmp/absent.json"
expect "an unreadable RPC answer is not 'published'" 1 "$tmp/open.xml" "$tmp/absent.json"

if [ "$fail" = 0 ]; then echo "aur-publish-state: 6 fixtures ok"; else echo "aur-publish-state: FAILED" >&2; fi
exit "$fail"
