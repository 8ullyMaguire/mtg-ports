# Agent 6 — P44 mage/xmage parity-close report

- Port: P44 (XMage, `magefree/mage`) — crate `port-p44-mage-xmage`
- Branch: `parity/p44-mage-xmage`, commit `a2b6fe5368179290454eb1ad13f0433e4cef2644` (not merged/pushed)
- Worktree: `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p44-mage-xmage`
- Outcome: harness UI gaps closed; gate, mutation, a11y, visual and check-parity all pass.

## Original observation (black box)

`xmage.today` returned HTTP 200; packaged release `mage-full_1.4.63-dev_2026-11-17_18-06.zip`
(tag `xmage_1.4.63V2`) was downloaded and run as a desktop app under
`Xvfb :99 -screen 0 1280x900x24` with
`java -Xmx2000m -Dfile.encoding=UTF-8 -jar lib/mage-client-1.4.63.jar`.
Client logged `Client start up time: 33 seconds` and a non-fatal JavaFX warning
(`JavaFX is not supported by your system... No toolkit found`) while the Swing client ran.
Captured reference surfaces: Connect to server dialog, Deck Editor, Card Viewer. No sign-in,
no data submitted, no upstream source read. XMage is a fixed-size Swing desktop client, so
390x844 original screenshots are N/A. The port's own scope row P44-01 keeps the XMage
client/server UI out-of-scope (P44 is a reference-oracle harness).

## Local gaps found and fixed (clean-room, 3 embedded assets kept)

1. **P44-G1 (P2, functional/UX)** — import/compare feedback was written into `#compare-result`
   at the page bottom (measured 1357px below the viewport after an import, with
   `scrollY=160`). Added per-form `role=status aria-live=polite` regions with inline
   confirmations/errors and disabled+`aria-busy` buttons during requests.
2. **P44-G2 (P2, functional/UX)** — comparison results were only raw JSON and history only
   one-line summaries. Added a structured result (verdict badge, counts, captioned/scoped
   case table with per-case status and diff paths, expected-vs-actual details, raw JSON in a
   details block) and expandable history reports from existing `/api/comparisons` data.
3. **P44-G3 (P2, functional)** — stored snapshots could not be inspected in the UI and
   provenance had no UI. Added lazy-expanding snapshot case views via `/api/oracle/{id}` and
   `/api/engine/{id}`, plus a Provenance list from `/api/provenance`. Route count remains 16;
   UI assets remain 3.
4. **P44-G4 (P2, a11y)** — added skip link, semantic status `<dl>`, table captions and
   `scope=col`, focus-visible styling for links/summaries, and hash wrapping. A first pass
   caused 390px mobile overflow (`scrollWidth 583` from an unwrapped sha256 span); fixed and
   re-verified at `scrollWidth 390` on dashboard, results and history.
5. **P44-G5 (P3, UX)** — refresh failures no longer leave lists stuck on "Loading…"; status
   values wrap instead of splitting mid-token on mobile.
6. **P44-G6 (P3, scope)** — XMage's Swing client/server UI and mobile layout are intentionally
   not cloned (P44-01); recorded as left-out-of-scope.

## Files changed

- `crates/port-p44-mage-xmage/assets/{index.html,style.css,app.js}`
- `scripts/gate-port-p44-mage-xmage.sh` (smoke asserts new UI contract markers)
- `parity/P44-mage-xmage.csv` (P44-04 / P44-06 evidence only; still 6 rows)
- `docs/visual-pass/parity-close-2026-12-23/` (paired screenshots, a11y/metrics JSON, README)

## Evidence

- Screenshots: `docs/visual-pass/parity-close-2026-12-23/P44-{before,after}-{local,orig}-*.png`
  (14 P44 PNGs copied to workspace `shots/`).
- Before desktop dashboard, before mobile dashboard, before original Connect dialog / Deck
  Editor / Card Viewer; after local dashboard, structured results, history on desktop and
  mobile; after original unchanged.
- Browser walk re-driven at 1280x900 and 390x844; populated DOM check: no duplicate ids, no
  skipped heading levels, no dangling ARIA refs, no unlabelled controls, no empty buttons,
  skip link visible on focus (`top=12`, `outline=solid`).

## Gate output (exact)

```
$ CARGO_TARGET_DIR=$PWD/target bash scripts/gate-port-p44-mage-xmage.sh
== parity matrix ==
parity rows: 6; pass=2 blocked=0 out=4
== fixture hashes ==
== unit tests ==
test result: ok. 7 passed; 0 failed
== release build ==
== CLI smoke (actual release binary) ==
CLI smoke assertions: PASS
== HTTP + UI smoke (actual release binary) ==
HTTP + UI smoke assertions: PASS
mutation battery:
mutation killed: unknown surface validation disabled
mutation killed: case equality comparison returns true
mutation killed: duplicate case id check disabled
mutation killed: missing_engine status relabeled mismatch
mutation killed: parity verdict relabeled divergent
restored source sha256: 54069512344d16fa784007f9ed79c5476388f7094ca827a0d2bfb402919f70fe
mutation battery: 5/5 killed
PASS
```

```
$ bash scripts/check-parity.sh
parity ok: 46 files, 812 rows, pass=674 blocked=2 out-of-scope=136

$ a11y.js (SERVERS=p44 only)  -> PASS port-p44-mage-xmage issues=0; AUDITED 1 passed=1 failed=0
$ audit.js (SERVERS=p44 only) -> PASS port-p44-mage-xmage; AUDITED 1 passed=1 failed=0
```

## Remaining / blocked

- P44-03 and P44-05 upstream XMage card-interaction and rules/card-text corpora remain
  unsupplied and out-of-scope (unchanged from baseline).
- No task blockers; original was observed successfully. All local servers/Xvfb processes
  were stopped.
