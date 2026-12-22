#!/usr/bin/env bash
# Fast parity-contract guard (no build): every parity/*.csv must have the exact
# columns, non-empty fields, allowed statuses and unique row ids.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
python3 - <<'PY'
import csv, glob, sys
required = ['id','upstream','surface','behavior','test','status','evidence']
files = sorted(glob.glob('parity/*.csv'))
if not files:
    sys.exit('no parity csv files')
rows = 0
counts = {'pass': 0, 'blocked': 0, 'out-of-scope': 0}
for p in files:
    with open(p, newline='') as fh:
        reader = csv.DictReader(fh)
        if reader.fieldnames != required:
            sys.exit(f'{p}: columns {reader.fieldnames} != {required}')
        seen = set()
        for r in reader:
            rows += 1
            for k in required:
                if not (r.get(k) or '').strip():
                    sys.exit(f'{p}: empty {k} in {r.get("id")}')
            if r['status'] not in counts:
                sys.exit(f'{p}: bad status {r["status"]}')
            if r['id'] in seen:
                sys.exit(f'{p}: duplicate id {r["id"]}')
            seen.add(r['id'])
            counts[r['status']] += 1
print(f'parity ok: {len(files)} files, {rows} rows, '
      f'pass={counts["pass"]} blocked={counts["blocked"]} out-of-scope={counts["out-of-scope"]}')
PY
