# 1.0.0 gate review — 2026-11-30 (HEAD `9a9d4c3`, `0.5.0-dev`)

The gate is `docs/VERSIONING.md`. This review measures each of its five items against the
tree at `9a9d4c3` and records what is **not** yet green. A green item carries the command or
path that proves it; an item without one is open. **Superseded by the re-review at the end
of this file (`20da55a`, 2026-12-02), where all five items are green.**

| # | Item | State at `9a9d4c3` |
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

---

# Re-review — 2026-12-02 (HEAD `20da55ad5932744182779b65f077ed34e573ffed`, `0.5.0-dev`)

All five items are green at `20da55a`. This is the commit the 1.0.0 release is cut from; the
only remaining act is the version bump and `git tag -s v1.0.0`, which is a release step, not
a gate item.

| # | Item | State |
|---|---|---|
| 1 | Scope complete: every README command on two WMs | **green** |
| 2 | No known reproducible bug on a clean install | green as measured |
| 3 | Frozen interfaces documented and stable | **green** |
| 4 | Green gates at the release commit | **green** |
| 5 | README limitations accurate | green as measured |

## 1. The six commands are now run, on both WMs

`scripts/e2e.sh` invokes each of the six previously unexercised commands, and the runs below
are the proof, not a grep: xfwm4 253/253 and openbox 251/251. The coverage found two real
defects, both fixed in `20da55a` (a `frame-desktop` frame undone by `normalize_camera` in the
same apply; `toggle-desktop` learning the parked rectangle as the window's world position).

    $ for c in zoom-in frame-desktop toggle-desktop split-terminal doctor save; \
        do printf '%s %s\n' "$c" "$(grep -c "\b$c\b" scripts/e2e.sh)"; done
    zoom-in 7
    frame-desktop 6
    toggle-desktop 7
    split-terminal 6
    doctor 7
    save 8

## 3. The compatibility promise is written down

`docs/COMMANDS.md` § *Frozen interfaces* states the promise for the command surface, the
exit status, `layout.json` `version: 2`, the documented `config.json` keys and the socket
envelope; `docs/API-REFERENCE.md` § *Frozen in 1.x* says the same for the API. A break waits
for 2.0.

## 4. Green gates at the release commit `20da55a`

Built at the commit under test (`cargo build --release`, binary stamped `20da55a`; the soak's
`health-selftest` preflight also refuses a stale binary).

    $ cargo test
    running 80 tests   ... test result: ok. 80 passed; 0 failed
    running 61 tests   ... test result: ok. 61 passed; 0 failed
    running 10 tests   ... test result: ok. 10 passed; 0 failed
    doc-tests: 0 run, 0 failed (2 binaries)
    real 0m13s

    $ scripts/e2e.sh
    e2e: 253 passed, 0 failed (wm=xfwm4)     real 1m55s

    $ scripts/e2e.sh --wm openbox
    e2e: 251 passed, 0 failed (wm=openbox)   real 1m44s

    $ scripts/e2e-soak.sh --wm openbox --runs 3
    soak preflight  health-selftest: ok
    soak 1/3  e2e: 251 passed, 0 failed (wm=openbox)  104s
    soak 2/3  e2e: 251 passed, 0 failed (wm=openbox)  104s
    soak 3/3  e2e: 251 passed, 0 failed (wm=openbox)  104s
    soak: 3/3 runs green (wm=openbox)   rc=0

Both WMs, three repeats, zero failures: the `docs/VERSIONING.md` condition 4 bar of "one green
second-WM run is not evidence" is met.
