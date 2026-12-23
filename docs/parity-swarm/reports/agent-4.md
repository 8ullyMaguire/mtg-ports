# Agent 4 — P36 CardConjurer parity-close report

- **Port:** P36 CardConjurer / crate `port-p36-cardconjurer`
- **Worktree / branch:** `/home/alvaro/code-local/rust/mtg-ports-parity-wt/p36-cardconjurer` @ `parity/p36-cardconjurer`
- **Commit:** `51dc5f1789db7c37e7d99c0834f80287b078d81a` (not merged/pushed)
- **Original observed:** live `https://cardconjurer.com/` as a black box in headless Chromium (`browser_exec`, session `swarm-p36`) at 1280x900 and 390x844. X11 desktop `computer_use` unavailable. No upstream source, art, CSS, markup, fonts, card data or fixtures were inspected or copied.
- **Local launched:** `port-p36-cardconjurer --data-dir /tmp/p36-data2 serve --addr 127.0.0.1:18036` (healthz ok, cards=14 templates=6 fonts=2).

## What was audited

Original: `/` landing (green brand header, welcome hero, featured rendered card, Start Conjuring CTA, footer), `/creator` (green header, left checkerboard preview stage, right Frames/Text/Images/Actions tabs, template/card selectors, frame grid), `/template` (Saved Templates, Template Creator, Template Combiner), `/about`.

Local before/after: `/`, `/creator`, `/cards`, `/cards/1`, `/cards/1/edit`, `/cards/new`, `/templates`, `/template`, `/templates/gold-showcase/edit`, `/templates/new`, `/sheet`, `/fonts`, `/about` on desktop + mobile. All observed local routes at 390x844 have `scrollWidth == clientWidth` (no horizontal overflow), no unlabeled controls and no broken images.

## Gaps closed

1. **P36-G1 (P2 visual) — brand header/nav/footer.** Original green brand bar with mark and active nav vs local near-black plain header. Fixed in `assets/app.css` + `src/main.rs`: green gradient brand bar, `CC` brand mark, `aria-current` active pill nav, footer with Explore/Local API links, mobile wrap.
2. **P36-G2 (P2 visual/functional) — home hero + route aliases.** Added home-only hero (`class="hero"`, eyebrow/headline/copy, `Start creating` CTA, clean-room fixture SVG card) and `/creator` (editor without hero), `/template` (templates), `/about` (clean-room About/asset boundary). Active nav maps Home/Creator/Cards.
3. **P36-G3 (P2 visual) — checkerboard preview.** Replaced flat radial preview-stage gradient with dark-green CSS checkerboard + card drop-shadow; sticky preview and mobile preview-first layout preserved.
4. **P36-G4 (P3 visual) — template thumbnails / mana tiles.** `/templates` now shows inline `<img class="tplthumb">` previews with alt text; `/fonts` mana symbols 56px with brighter captions/bordered tiles and `fontpreview` containment.
5. **P36-G5 (P2 functional/UX) — dead links / lost save status.** New card export links now `hidden` without href and `deleteBtn` disabled until saved; `app.js` updates links/delete state; separate `#previewStatus` aria-live region and `renderPreview(quiet)` preserve save confirmation. Re-driven UI: before save links hidden/delete disabled; after preview `Preview updated (2325683 bytes).`; after save `saved card #15 slug=after-fix-audit`, export hrefs populated, delete enabled.

## Left / out of scope

- **P36-G6 (P3):** original `/profile` account/online-save/subscription flows and `/template` Template Combiner are not ported (offline single-binary, no sign-in/pay per brief; template CRUD covered by P36-11).
- **P36-G7 (P3):** original proprietary frame/template art, WotC mana PNGs, third-party fonts and logo are not copied (already P36-15 out-of-scope); local uses procedural clean-room frames, CC text mark and clean-room fonts.

## Re-drive evidence

- After local screenshots: `docs/visual-pass/parity-close-2026-12-23/P36-after-local-*.png` (all walked routes desktop + mobile).
- After original paired screenshots: `P36-after-orig-{home,creator,templates,about}-{desktop,mobile}.png`; before paired shots under `P36-before-{local,orig}-*.png`.
- Key copies: `/home/alvaro/.hermes/profiles/coding/cache/scratch/parity-close-2026-12-23/shots/P36-*.png`.
- Fixed UI check: hero CTA `rgb(47, 122, 79)` = 5.23:1 white contrast; Playwright a11y `issues=0`.

## Gate outputs (exact)

`bash scripts/gate-port-p36-cardconjurer.sh`:

```
parity rows: 15; pass=14 blocked=0 out=1
CLI walk PASS (version/status/permissions/provenance/cards/crud/render svg+png+pdf/upload/template/sheet/export/import/errors)
HTTP walk PASS (API CRUD/render svg+png+pdf/upload/templates/fonts/sheet/export+import/UI/assets/errors)
restart persistence PASS
smoke walk: p36-cardconjurer CLI + HTTP + /healthz + UI + assets + restart restore PASS
mutation battery: 6/6 killed
P36 gate: PASS
```

Mutation kills: card name validation disabled; X mana symbol parser broken; remote art data URL prefix accepted; hybrid mana symbol rejected; card search filter never matches; built-in template write protection disabled.

Targeted Playwright gates (single-port `SERVERS=p36-servers.json`, `playwright-core` installed in scratch):

```
node scripts/visual-audit/a11y.js -> PASS port-p36-cardconjurer issues=0; AUDITED 1 passed=1 failed=0
node scripts/visual-audit/audit.js -> PASS port-p36-cardconjurer; AUDITED 1 passed=1 failed=0
```

`bash scripts/check-parity.sh`:

```
parity ok: 46 files, 812 rows, pass=674 blocked=2 out-of-scope=136
```

Parity rows changed: **P36-13** surface/behavior/evidence updated (still 15 rows; no new row).

## Files changed in worktree

- `crates/port-p36-cardconjurer/src/main.rs` — header/nav/footer shell, hero, `/creator` `/template` `/about`, template thumbnails, fonts/symbol markers, previewStatus, hidden unsaved links/disabled delete, title escaping.
- `crates/port-p36-cardconjurer/assets/app.css` — green brand header/active nav/footer, hero + contrast-safe CTA, checkerboard preview, thumbnails, symbol tiles, mobile rules.
- `crates/port-p36-cardconjurer/assets/app.js` — link/delete state sync, previewStatus, quiet save re-render.
- `scripts/gate-port-p36-cardconjurer.sh` — UI/route/CSS/JS assertions for fixed surfaces.
- `parity/P36-cardconjurer.csv` — P36-13 row updated.
- `docs/visual-pass/parity-close-2026-12-23/` — 46 paired before/after screenshots.

All servers stopped; no merge/push performed.
