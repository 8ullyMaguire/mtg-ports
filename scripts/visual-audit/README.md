# Visual and accessibility audit tooling

Clean-room Playwright scripts used for the 46-port visual pass and the
accessibility gate. These are development/audit tools only: they are not
shipped in the port binaries.

## Requirements

- Node.js + `npm install` in this directory (installs `playwright-core`)
- Chromium binary: `npx playwright-core install chromium --with-deps` (or set
  `CHROME_BIN` to an existing Chromium executable)
- Release binaries built with `CARGO_TARGET_DIR=$PWD/target cargo build --release --workspace`

## Run against the 46 local ports

The wrapper builds/starts nothing by itself; it starts each
`target/release/port-pXX-*` binary with a temporary `--data-dir`, waits for
`/healthz`, and shuts all servers down on exit.

```sh
# accessibility gate (fails if any port has a11y findings)
NODE_PATH="$PWD/scripts/visual-audit/node_modules" bash scripts/visual-audit/run.sh a11y

# desktop 1280x900 + mobile 390x844 screenshots and layout metrics
NODE_PATH="$PWD/scripts/visual-audit/node_modules" bash scripts/visual-audit/run.sh audit
```

Outputs:

- `a11y`: `docs/visual-pass/a11y/latest.json` (or `OUT_DIR`)
- `audit`: screenshots and `metrics.json` under `docs/visual-pass/audit-latest/`
  (or `OUT_DIR`)

You can also point the scripts at already-running servers by writing a
`servers.json` in the format of `servers.example.json` and setting `SERVERS`.

## What the accessibility gate checks

- single visible `h1`, no skipped heading levels, no duplicate `h1`
- labels/accessible names for inputs, selects, textareas and buttons
- image `alt` attributes
- duplicate ids, missing `aria-labelledby`/`aria-describedby`/`aria-controls`
  targets, focusable elements inside `aria-hidden="true"`, positive tabindex
- a `main` landmark
- visible keyboard focus indicator on the first eight tab stops in DOM order
- WCAG contrast (normal 4.5, large 3.0) against resolved backgrounds, including
  gradient backgrounds and translucent layers; disabled controls and SVG text
  are excluded

Each port is reported individually and the process exits non-zero if any port
fails.
