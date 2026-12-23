const { chromium } = require('playwright-core');
const fs = require('fs');
const path = require('path');
const os = require('os');

const serversFile = process.env.SERVERS || path.join(__dirname, 'servers.json');
const servers = JSON.parse(fs.readFileSync(serversFile, 'utf8'));
const out = process.env.OUT_DIR || path.resolve(__dirname, '../../docs/visual-pass/audit-latest');
fs.mkdirSync(out, { recursive: true });
function findChromium() {
  if (process.env.CHROME_BIN) return process.env.CHROME_BIN;
  const candidates = [];
  if (chromium.executablePath) {
    try { candidates.push(chromium.executablePath()); } catch (_) {}
  }
  const cache = path.join(os.homedir(), '.cache', 'ms-playwright');
  if (fs.existsSync(cache)) {
    for (const dir of fs.readdirSync(cache).filter(d => d.startsWith('chromium-')).sort().reverse()) {
      candidates.push(path.join(cache, dir, 'chrome-linux64', 'chrome'));
      candidates.push(path.join(cache, dir, 'chrome-linux', 'chrome'));
    }
  }
  for (const c of candidates) if (c && fs.existsSync(c)) return c;
  throw new Error('No Chromium found; run `npx playwright-core install chromium` or set CHROME_BIN');
}
const executablePath = findChromium();

(async () => {
  const browser = await chromium.launch({ executablePath, args: ['--no-sandbox'] });
  const results = [];
  for (const s of servers) {
    const rec = { name: s.name, port: s.port };
    const page = await browser.newPage();
    try {
      await page.goto(`http://localhost:${s.port}/`, { waitUntil: 'load', timeout: 15000 });
      await page.waitForTimeout(300);
      for (const [label, w, h] of [['desktop', 1280, 900], ['mobile', 390, 844]]) {
        await page.setViewportSize({ width: w, height: h });
        await page.waitForTimeout(200);
        const m = await page.evaluate(() => {
          const de = document.documentElement, b = document.body;
          const cs = getComputedStyle(b);
          const scrollable = el => {
            let cur = el.parentElement;
            while (cur && cur !== b) {
              const s = getComputedStyle(cur);
              if (/(auto|scroll)/.test(s.overflowX)) return true;
              cur = cur.parentElement;
            }
            return false;
          };
          const bad = [...document.querySelectorAll('body *')].map(e => {
            const r = e.getBoundingClientRect();
            return { tag: e.tagName, id: e.id, cls: (e.className || '').toString().slice(0, 40), w: Math.round(r.width), left: Math.round(r.left), right: Math.round(r.right), sw: e.scrollWidth, cw: e.clientWidth, txt: (e.textContent || '').trim().slice(0, 30), scrollable: scrollable(e) };
          }).filter(x => x.w > 0 && !x.scrollable && (x.right > de.clientWidth + 1 || (x.left < -1 && x.right > 0))).slice(0, 8);
          const sheets = [...document.styleSheets].length;
          const styles = [...document.querySelectorAll('style')].length;
          const links = [...document.querySelectorAll('link[rel=stylesheet]')].length;
          const vp = document.querySelector('meta[name=viewport]')?.content || '';
          return { title: document.title, sw: de.scrollWidth, cw: de.clientWidth, bg: cs.backgroundColor, color: cs.color, font: cs.fontFamily, sheets, styles, links, vp, h1: (document.querySelector('h1')?.innerText || '').slice(0, 60), text: (b.innerText || '').trim().slice(0, 120), bad, inputs: document.querySelectorAll('input,select,textarea,button').length, tables: document.querySelectorAll('table').length };
        });
        await page.screenshot({ path: path.join(out, `${s.name}-${label}.png`), fullPage: false });
        rec[label] = m;
      }
      rec.ok = ['desktop', 'mobile'].every(k => rec[k].sw <= rec[k].cw && rec[k].bad.length === 0 && (rec[k].sheets + rec[k].styles + rec[k].links) > 0 && rec[k].vp.includes('width=device-width'));
    } catch (e) { rec.error = String(e).slice(0, 200); rec.ok = false; }
    await page.close();
    results.push(rec);
    console.log(`${rec.ok ? 'PASS' : 'FAIL'} ${s.name}`);
  }
  fs.writeFileSync(path.join(out, 'metrics.json'), JSON.stringify(results, null, 1));
  await browser.close();
  const failed = results.filter(r => !r.ok).length;
  console.log(`AUDITED ${results.length} passed=${results.length - failed} failed=${failed}`);
  process.exit(failed ? 1 : 0);
})();
