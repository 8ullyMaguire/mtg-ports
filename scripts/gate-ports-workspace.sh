#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cargo build --workspace
python3 - <<'PY'
import csv, glob, sys
required = ['id','upstream','surface','behavior','test','status','evidence']
files = sorted(glob.glob('parity/*.csv'))
if not files:
    sys.exit('no parity csv files')
rows = 0
for p in files:
    with open(p, newline='') as fh:
        reader = csv.DictReader(fh)
        if reader.fieldnames != required:
            sys.exit(f'{p}: columns {reader.fieldnames} != {required}')
        for r in reader:
            rows += 1
            for k in required:
                if not (r.get(k) or '').strip():
                    sys.exit(f'{p}: empty {k} in {r.get("id")}')
            if r['status'] not in {'pass','blocked','out-of-scope'}:
                sys.exit(f'{p}: bad status {r["status"]}')
    print(f'{p}: ok')
print(f'workspace gate: {len(files)} parity files, {rows} rows, all columns/statuses present')
PY
