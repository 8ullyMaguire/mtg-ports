#!/usr/bin/env bash
# Workspace gate: builds the whole workspace, validates every parity CSV, builds
# every release binary and probes /healthz on each one.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

echo "workspace build:"
cargo build --workspace

python3 - <<'PY'
import csv, glob, sys
required = ['id','upstream','surface','behavior','test','status','evidence']
files = sorted(glob.glob('parity/*.csv'))
if not files:
    sys.exit('no parity csv files')
rows = 0
status_counts = {'pass': 0, 'blocked': 0, 'out-of-scope': 0}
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
            if r['status'] not in status_counts:
                sys.exit(f'{p}: bad status {r["status"]}')
            status_counts[r['status']] += 1
    print(f'{p}: ok')
print(f'workspace gate: {len(files)} parity files, {rows} rows, '
      f'pass={status_counts["pass"]} blocked={status_counts["blocked"]} out-of-scope={status_counts["out-of-scope"]}')
PY

echo "release build (workspace):"
cargo build --release --workspace

TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
echo "healthz probe (every release binary):"
python3 - "$TARGET_DIR" "$ROOT" <<'PY'
import json, os, shutil, socket, subprocess, sys, tempfile, time, urllib.request

target_dir, root = sys.argv[1], sys.argv[2]
meta = json.loads(subprocess.check_output(
    ['cargo', 'metadata', '--format-version', '1', '--no-deps'], cwd=root))
bins = []
for pkg in meta['packages']:
    if not pkg['name'].startswith('port-'):
        continue
    for t in pkg['targets']:
        if 'bin' in t['kind']:
            bins.append((pkg['name'], t['name']))
bins.sort()
if len(bins) != 46:
    sys.exit(f'expected 46 port binaries, found {len(bins)}')

failures = []
for pkg, bin_name in bins:
    exe = os.path.join(target_dir, 'release', bin_name)
    if not os.access(exe, os.X_OK):
        failures.append((bin_name, 'missing release executable'))
        continue
    data_dir = tempfile.mkdtemp(prefix=f'ws-health-{bin_name}-')
    sock = socket.socket(); sock.bind(('127.0.0.1', 0))
    port = sock.getsockname()[1]; sock.close()
    proc = subprocess.Popen(
        [exe, '--data-dir', data_dir, 'serve', '--addr', f'127.0.0.1:{port}'],
        stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
    ok = None
    deadline = time.time() + 30
    while time.time() < deadline:
        if proc.poll() is not None:
            break
        try:
            with urllib.request.urlopen(f'http://127.0.0.1:{port}/healthz', timeout=2) as resp:
                health = json.loads(resp.read().decode())
            if resp.status == 200 and health.get('status') == 'ok':
                ok = health
                break
        except Exception:
            time.sleep(0.15)
    if ok is None:
        detail = ''
        if proc.poll() is not None and proc.stderr:
            detail = proc.stderr.read().decode()[-300:]
        failures.append((bin_name, f'healthz probe failed (rc={proc.poll()}) {detail}'))
    else:
        missing = [k for k in ('port', 'version', 'runtime') if not ok.get(k)]
        if missing:
            failures.append((bin_name, f'healthz payload missing {missing}'))
        else:
            print(f"  ok {bin_name:<34} port={ok['port']} version={ok['version']} runtime={ok['runtime']}")
    proc.terminate()
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        proc.kill(); proc.wait()
    shutil.rmtree(data_dir, ignore_errors=True)

if failures:
    for name, why in failures:
        print(f'FAIL {name}: {why}')
    sys.exit(f'healthz probe failed for {len(failures)} binaries')
print(f'healthz probe: {len(bins)}/{len(bins)} release binaries answered /healthz')
PY

echo "PASS"
