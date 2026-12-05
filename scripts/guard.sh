#!/usr/bin/env bash
# Repair the one state the unit cannot: the daemon is not running and nothing is
# going to start it (a clean stop, or a start that hit start-limit-hit). The
# 12-hour soak found the 2026-12-04 gap five hours late; this closes it in ten
# minutes. Exit 0 either way: a repair is not a failure of the box.
set -uo pipefail
systemctl --user is-active --quiet pergola.service && exit 0
echo "pergola-guard: daemon was not active; starting pergola.service"
systemctl --user start pergola.service
sleep 2
systemctl --user is-active --quiet pergola.service || { echo "pergola-guard: still inactive after start"; exit 1; }
