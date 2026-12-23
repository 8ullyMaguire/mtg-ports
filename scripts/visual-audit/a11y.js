const { chromium } = require('playwright-core');
const fs = require('fs');
const path = require('path');
const os = require('os');

const serversFile = process.env.SERVERS || path.join(__dirname, 'servers.json');
const servers = JSON.parse(fs.readFileSync(serversFile, 'utf8'));
const out = process.env.OUT_DIR || path.resolve(__dirname, '../../docs/visual-pass/a11y');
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

async function inspect(page) {
  return await page.evaluate(() => {
    const issues = [];
    const add = (check, detail) => issues.push({ check, detail: String(detail).slice(0, 220) });
    const visible = el => {
      const cs = getComputedStyle(el);
      if (cs.display === 'none' || cs.visibility === 'hidden' || parseFloat(cs.opacity) === 0) return false;
      const r = el.getBoundingClientRect();
      return r.width > 0 && r.height > 0;
    };
    const nameOf = el => {
      if (el.getAttribute('aria-label')) return el.getAttribute('aria-label').trim();
      const lb = el.getAttribute('aria-labelledby');
      if (lb) {
        const t = lb.split(/\s+/).map(id => document.getElementById(id)?.textContent || '').join(' ').trim();
        if (t) return t;
      }
      if (el.id) {
        const l = document.querySelector(`label[for="${CSS.escape(el.id)}"]`);
        if (l && l.textContent.trim()) return l.textContent.trim();
      }
      const wrap = el.closest('label');
      if (wrap && wrap.textContent.trim()) return wrap.textContent.trim();
      if (el.tagName === 'BUTTON' || el.tagName === 'A') return (el.innerText || el.getAttribute('title') || '').trim();
      if (el.tagName === 'INPUT' && ['submit', 'button', 'reset'].includes(el.type)) return (el.value || el.getAttribute('title') || '').trim();
      return (el.getAttribute('title') || '').trim();
    };

    // Heading hierarchy
    const headings = [...document.querySelectorAll('h1,h2,h3,h4,h5,h6')].filter(visible);
    if (!headings.length) add('heading', 'no visible headings');
    else {
      if (!headings.some(h => h.tagName === 'H1')) add('heading', 'no h1');
      if (headings.filter(h => h.tagName === 'H1').length > 1) add('heading', 'multiple h1 elements');
      let prev = 0;
      for (const h of headings) {
        const lvl = Number(h.tagName[1]);
        if (prev && lvl > prev + 1) add('heading', `skipped from h${prev} to h${lvl}: "${(h.innerText || '').trim().slice(0, 50)}"`);
        prev = lvl;
      }
    }

    // Form labels
    for (const el of document.querySelectorAll('input,select,textarea')) {
      if (!visible(el)) continue;
      if (el.type === 'hidden' || el.type === 'submit' || el.type === 'button' || el.type === 'reset') continue;
      if (!nameOf(el)) add('label', `<${el.tagName.toLowerCase()}${el.type ? ' type=' + el.type : ''}${el.name ? ' name=' + el.name : el.id ? ' id=' + el.id : ''}> has no label/aria-label`);
    }
    for (const el of document.querySelectorAll('button')) {
      if (!visible(el)) continue;
      if (!nameOf(el)) add('label', '<button> has no accessible name');
    }
    for (const el of document.querySelectorAll('img')) {
      if (!el.hasAttribute('alt')) add('aria', `<img src="${(el.getAttribute('src') || '').slice(0, 60)}"> missing alt`);
    }

    // ARIA references + duplicates + hidden focusables
    const ids = new Map();
    for (const el of document.querySelectorAll('[id]')) ids.set(el.id, (ids.get(el.id) || 0) + 1);
    for (const [id, n] of ids) if (n > 1) add('aria', `duplicate id "${id}" (${n})`);
    for (const el of document.querySelectorAll('[aria-labelledby],[aria-describedby],[aria-controls]')) {
      for (const attr of ['aria-labelledby', 'aria-describedby', 'aria-controls']) {
        const v = el.getAttribute(attr);
        if (!v) continue;
        for (const id of v.split(/\s+/)) if (!document.getElementById(id)) add('aria', `${attr} references missing id "${id}" on <${el.tagName.toLowerCase()}>`);
      }
    }
    for (const el of document.querySelectorAll('[aria-hidden="true"]')) {
      for (const f of el.querySelectorAll('a[href],button,input,select,textarea,[tabindex]')) {
        if (visible(f) && f.tabIndex >= 0) add('aria', `focusable <${f.tagName.toLowerCase()}> inside aria-hidden="true"`);
      }
    }
    // positive tabindex / focus order
    for (const el of document.querySelectorAll('[tabindex]')) {
      const ti = Number(el.getAttribute('tabindex'));
      if (ti > 0) add('focus', `positive tabindex=${ti} on <${el.tagName.toLowerCase()}> "${(el.innerText || '').trim().slice(0, 30)}"`);
    }
    // Landmark
    if (!document.querySelector('main, [role="main"]')) add('aria', 'no main landmark');

    // Contrast helper (gradient-aware)
    const parseColor = s => {
      const m = String(s).match(/rgba?\(([^)]+)\)/);
      if (!m) return null;
      const p = m[1].split(/[,\s\/]+/).filter(Boolean).map(Number);
      return { r: p[0], g: p[1], b: p[2], a: p.length > 3 ? p[3] : 1 };
    };
    const lum = c => {
      const f = v => { v /= 255; return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4); };
      return 0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b);
    };
    const ratio = (a, b) => { const l1 = lum(a), l2 = lum(b); return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05); };
    const blend = (fg, bg) => ({ r: fg.r * fg.a + bg.r * (1 - fg.a), g: fg.g * fg.a + bg.g * (1 - fg.a), b: fg.b * fg.a + bg.b * (1 - fg.a), a: 1 });
    const over = (fg, bg) => fg.a >= 1 ? fg : ({ r: fg.r * fg.a + bg.r * (1 - fg.a), g: fg.g * fg.a + bg.g * (1 - fg.a), b: fg.b * fg.a + bg.b * (1 - fg.a), a: 1 });
    const bgResolve = el => {
      if (!el || el.nodeType !== 1) return [{ r: 255, g: 255, b: 255, a: 1 }];
      const cs = getComputedStyle(el);
      let parents = bgResolve(el.parentElement);
      const bc = parseColor(cs.backgroundColor);
      if (bc && bc.a > 0) parents = parents.map(p => over(bc, p));
      const bgi = cs.backgroundImage;
      if (bgi && bgi !== 'none' && /gradient\(/i.test(bgi)) {
        const stops = [];
        for (const m of bgi.matchAll(/rgba?\([^)]+\)/g)) { const c = parseColor(m[0]); if (c && c.a > 0) stops.push(c); }
        if (stops.length) return stops.flatMap(st => parents.map(p => over(st, p)));
      }
      return parents;
    };
    let worst = [];
    for (const el of document.querySelectorAll('body *')) {
      if (!visible(el)) continue;
      if (el.closest('script,style,noscript,svg')) continue;
      if (el.closest('.sr-only') || el.classList.contains('sr-only')) continue;
      if (el.disabled) continue;
      const direct = [...el.childNodes].filter(n => n.nodeType === 3 && n.textContent.trim()).map(n => n.textContent.trim()).join(' ').slice(0, 50);
      if (!direct) continue;
      const cs = getComputedStyle(el);
      if (cs.visibility === 'hidden' || cs.display === 'none') continue;
      const fg0 = parseColor(cs.color);
      if (!fg0) continue;
      const bgs = bgResolve(el);
      let min = 99;
      for (const bg of bgs) {
        const fg = fg0.a < 1 ? blend(fg0, bg) : fg0;
        min = Math.min(min, ratio(fg, bg));
      }
      const size = parseFloat(cs.fontSize);
      const bold = parseInt(cs.fontWeight, 10) >= 700;
      const large = size >= 24 || (size >= 18.66 && bold);
      const need = large ? 3.0 : 4.5;
      if (min < need) worst.push({ tag: el.tagName, cls: String(el.className || '').slice(0, 40), text: direct, ratio: Number(min.toFixed(2)), need });
    }
    worst.sort((a, b) => a.ratio - b.ratio);
    for (const w of worst.slice(0, 6)) add('contrast', `${w.tag}.${w.cls} "${w.text}" ratio ${w.ratio} < ${w.need}`);
    if (worst.length > 6) issues.push({ check: 'contrast', detail: `... ${worst.length - 6} more low-contrast text elements` });

    return { issues, counts: { headings: headings.length, focusables: document.querySelectorAll('a[href],button,input,select,textarea,[tabindex]').length } };
  });
}

async function focusCheck(page) {
  const issues = [];
  const seq = [];
  const count = await page.evaluate(() => document.querySelectorAll('a[href],button,input,select,textarea,[tabindex]').length);
  if (count === 0) return { issues, seq };
  await page.locator('body').click({ position: { x: 1, y: 1 } }).catch(() => {});
  for (let i = 0; i < 8; i++) {
    await page.keyboard.press('Tab');
    const info = await page.evaluate(() => {
      const el = document.activeElement;
      if (!el || el === document.body) return null;
      const cs = getComputedStyle(el);
      const tag = el.tagName.toLowerCase();
      const name = (el.getAttribute('aria-label') || el.innerText || el.getAttribute('name') || el.id || '').trim().slice(0, 40);
      return { tag, name, outlineStyle: cs.outlineStyle, outlineWidth: parseFloat(cs.outlineWidth) || 0, boxShadow: cs.boxShadow };
    });
    if (!info) break;
    seq.push(info);
    const ring = (info.outlineStyle !== 'none' && info.outlineWidth > 0) || (info.boxShadow && info.boxShadow !== 'none');
    if (!ring && ['button', 'a', 'input', 'select', 'textarea'].includes(info.tag)) {
      issues.push({ check: 'focus', detail: `no visible focus indicator on tab stop ${i + 1}: <${info.tag}> "${info.name}"` });
    }
  }
  if (!seq.length && count > 0) issues.push({ check: 'focus', detail: 'no keyboard focusable elements reached by Tab' });
  return { issues, seq };
}

(async () => {
  const browser = await chromium.launch({ executablePath, args: ['--no-sandbox'] });
  const results = [];
  for (const s of servers) {
    const rec = { name: s.name, port: s.port, issues: [] };
    const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
    try {
      await page.goto(`http://localhost:${s.port}/`, { waitUntil: 'load', timeout: 15000 });
      await page.waitForTimeout(250);
      const r = await inspect(page);
      rec.issues.push(...r.issues);
      rec.counts = r.counts;
      const f = await focusCheck(page);
      rec.issues.push(...f.issues);
      rec.focus = f.seq;
    } catch (e) { rec.error = String(e).slice(0, 250); }
    await page.close();
    rec.ok = !rec.error && rec.issues.length === 0;
    results.push(rec);
    console.log(`${rec.ok ? 'PASS' : 'FAIL'} ${s.name} issues=${rec.issues.length}${rec.error ? ' error=' + rec.error : ''}`);
    for (const i of rec.issues.slice(0, 8)) console.log(`   - [${i.check}] ${i.detail}`);
  }
  fs.writeFileSync(path.join(out, 'latest.json'), JSON.stringify(results, null, 1));
  await browser.close();
  const failed = results.filter(r => !r.ok).length;
  console.log(`AUDITED ${results.length} passed=${results.length - failed} failed=${failed}`);
  process.exit(failed ? 1 : 0);
})();
