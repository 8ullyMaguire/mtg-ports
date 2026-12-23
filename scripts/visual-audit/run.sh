#!/usr/bin/env bash
# Start all 46 release binaries, run the Playwright visual and/or a11y audit,
# then stop the servers. Usage: bash scripts/visual-audit/run.sh [a11y|audit|all]
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
MODE="${1:-a11y}"
case "$MODE" in a11y|audit|all) ;; *) echo "usage: $0 [a11y|audit|all]" >&2; exit 2;; esac

python3 - "$ROOT" "$MODE" <<'PY'
import json, os, signal, socket, subprocess, sys, tempfile, time, urllib.request, glob
root, mode = sys.argv[1], sys.argv[2]
servers = []
procs = []
def free_port():
    s = socket.socket(); s.bind(('127.0.0.1', 0)); p = s.getsockname()[1]; s.close(); return p
try:
    for d in sorted(glob.glob(os.path.join(root, 'crates', 'port-p*'))):
        if not os.path.isdir(d):
            continue
        name = os.path.basename(d)
        binary = os.path.join(root, 'target', 'release', name)
        if not os.path.isfile(binary):
            sys.exit(f'missing release binary: {binary}; run CARGO_TARGET_DIR=$PWD/target cargo build --release --workspace first')
        port = free_port()
        data = tempfile.mkdtemp(prefix=f'visual-audit-{name}-')
        p = subprocess.Popen([binary, '--data-dir', data, '--headless', 'serve', '--addr', f'127.0.0.1:{port}'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
        procs.append(p)
        servers.append({'name': name, 'port': port})
    for s in servers:
        ok = False
        for _ in range(80):
            try:
                with urllib.request.urlopen(f"http://127.0.0.1:{s['port']}/healthz", timeout=1) as r:
                    if r.status == 200:
                        ok = True; break
            except Exception:
                time.sleep(0.25)
        if not ok:
            sys.exit(f"server did not become healthy: {s['name']} port {s['port']}")
    sf = tempfile.NamedTemporaryFile('w', suffix='.json', delete=False)
    json.dump(servers, sf); sf.close()
    env = os.environ.copy()
    env['SERVERS'] = sf.name
    env.setdefault('OUT_DIR', os.path.join(root, 'docs', 'visual-pass', 'a11y' if mode == 'a11y' else 'audit-latest'))
    scripts = ['a11y.js', 'audit.js'] if mode == 'all' else [f'{mode}.js']
    rc = 0
    for sc in scripts:
        print(f'--- running scripts/visual-audit/{sc} ---', flush=True)
        r = subprocess.run(['node', os.path.join(root, 'scripts', 'visual-audit', sc)], env=env)
        rc = rc or r.returncode
    sys.exit(rc)
finally:
    for p in procs:
        try:
            os.killpg(os.getpgid(p.pid), signal.SIGTERM)
        except Exception:
            try: p.terminate()
            except Exception: pass
PY
