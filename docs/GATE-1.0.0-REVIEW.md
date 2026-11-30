# 1.0.0 gate review — 2026-11-30 (HEAD `9a9d4c3`, `0.5.0-dev`)

The gate is `docs/VERSIONING.md`. This review measures each of its five items against the
tree at `9a9d4c3` and records what is **not** yet green. A green item carries the command or
path that proves it; an item without one is open.

| # | Item | State |
|---|---|---|
| 1 | Scope complete: every README command on two WMs | **OPEN** (coverage) |
| 2 | No known reproducible bug on a clean install | green as measured |
| 3 | Frozen interfaces documented and stable | **OPEN** (no stability statement) |
| 4 | Green gates: `cargo test` + `e2e.sh` + openbox soak ×3 at the release commit | **NOT RE-MEASURED at HEAD** |
| 5 | README limitations accurate | green as measured |

## 1. Scope complete — OPEN, on command coverage not on WM count

Two WMs is satisfied: only **xfwm4** and **openbox** are installed on this host
(`command -v` 2026-11-30: mutter, kwin_x11, i3 all absent), and both are green in the e2e
(BACKLOG.md "A tile is never smaller…": xfwm4 234/234, openbox 232/232, 2026-11-30).

What is not measured is *every command*. `scripts/e2e.sh` exercises 39 of the 45 README/CLI
command names I grepped; six are never invoked, so their two-WM behaviour rests on the "any EWMH WM"
claim rather than on a run:

    zoom-in  frame-desktop  toggle-desktop  split-terminal  doctor  save

(`grep -n '\b<cmd>\b' scripts/e2e.sh` returns nothing for each; `zoom-out` is exercised,
`zoom-in` is not.) Closing this needs assertions for those six on both WMs, or an explicit
VERSIONING.md amendment saying which commands are not geometry-bearing and why.

## 2. No known reproducible bugs — green as measured

The open backlog is exactly one item (`BACKLOG.md` → `## Open` → `### \`arrange\` picks the
split axis…`), and it is a shape-quality item with a "done when", not a reproducible
defect. No issue tracker is used for this repo; the backlog is the tracker.

## 3. Frozen interfaces — OPEN on the stability statement

Documented: `docs/COMMANDS.md`, `docs/API-REFERENCE.md` (regenerated for `daemon --replace`
in `9a9d4c3`), and `layout.json` `version: 2` (`README.md:394`). Not documented: the
compatibility *promise* — nothing in `COMMANDS.md` or `API-REFERENCE.md` states that a
`1.0.0` document loads in every later `1.x`, which is the half of the gate item a reader or
script author needs. `grep -i 'stable\|frozen' docs/COMMANDS.md docs/API-REFERENCE.md`
returns nothing.

## 4. Green gates — not re-measured at HEAD

`cargo test` and the two-WM e2e were last measured before the `#629` daemon fix
(`1475e21`, `9a9d4c3`). The gate asks for the suite on the *release commit*, and
specifically `scripts/e2e-soak.sh --wm openbox --runs 3` exiting 0 — one green Openbox run
is not evidence per VERSIONING.md. Neither has been run at `9a9d4c3`. Not run in this
review either: two heavy admission slots were held by live sessions
(`pi-admit status`: `heavy slots held 2 >= 2`).

## 5. Documented limitations — green as measured

`README.md:406` `## Known limitations` names the four real ones: X11 only, the two measured
WMs with their assertion counts and the Openbox-soak caveat, off-screen clamping by xfwm4,
and size-hint fitting. Each is checkable against code in this tree; none is a stale claim
about a fixed behaviour.

## What remains before `1.0.0`

1. e2e coverage (or a VERSIONING.md amendment) for the six commands above — item 1.
2. A stability/compatibility paragraph in `docs/COMMANDS.md` and `docs/API-REFERENCE.md`
   naming `layout.json version: 2` — item 3.
3. `cargo test`, `scripts/e2e.sh`, and `scripts/e2e-soak.sh --wm openbox --runs 3` at the
   then-release commit, with the output pasted here — item 4.
