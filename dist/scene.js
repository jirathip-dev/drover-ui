// Authentic v1 Drover full-screen animated Scene (ported from drover-archive/web/src/scene.ts, zero Blocks)
const NS = 'http://www.w3.org/2000/svg';
const M64 = (1n << 64n) - 1n;
const H = document.documentElement;
const noise = (i, s = 0) => {
  const n = (BigInt(i) * 1664525n + BigInt(s) * 1013904223n) & M64;
  return Number(((n ^ (n >> 13n)) * 1274126177n) % 65536n) / 65535;
};
const f1 = (n) => +n.toFixed(1);
const WIND = { period: 5.2, canopy: 2.8, grass: 2.1 };
const phase = (t) => (t * 2 * Math.PI) / WIND.period;
const anchor = (x) => ((x % 390) / 390) * 2 * Math.PI * 0.7;
const sway = (t, a, amp) => amp * (0.74 * Math.sin(phase(t) + a) + 0.26 * Math.sin(1.93 * phase(t) + a * 1.7));
const bend = (t, x, amp) => amp * (0.8 * Math.sin(phase(t) - x * 0.028) + 0.2 * Math.sin(1.9 * phase(t) - x * 0.011));
const ell = (x, y, rx, ry, fill, op = 1) =>
  `<ellipse cx="${f1(x)}" cy="${f1(y)}" rx="${f1(rx)}" ry="${f1(ry)}" fill="${fill}"${op < 1 ? ` opacity="${op}"` : ''}/>`;
const rect = (x, y, w, h, fill, op = 1) =>
  `<rect x="${f1(x)}" y="${f1(y)}" width="${f1(w)}" height="${f1(h)}" fill="${fill}"${op < 1 ? ` opacity="${op}"` : ''}/>`;

function esc(s) {
  return String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
}

function nodes(html) {
  const tpl = document.createElement('template');
  tpl.innerHTML = html;
  return [...tpl.content.childNodes];
}

function clouds() {
  let s = '';
  for (const copy of [0, 780]) {
    for (let i = 0; i < 6; i++) {
      const x = i * 130 + 45 + copy;
      const y = 36 + noise(i, 30) * 86;
      for (let j = 0; j < 5; j++) {
        s += ell(x + j * 12, y - noise(j, i) * 9, 18, 5 + noise(j, 2) * 5, 'var(--cl)');
      }
    }
  }
  return `<svg viewBox="0 0 1560 320" preserveAspectRatio="none" aria-hidden="true">${s}</svg>`;
}

function nightSky() {
  let s = '';
  for (const k of [-390, 0, 390]) {
    for (let b = 0; b < 6; b++) {
      s += `<path d="M${k - 60} 220Q${k + 60} 74 ${k + 220} 3Q${k + 275} -20 ${k + 335} -32" stroke-width="${66 - b * 8}"/>`;
    }
  }
  s = `<g class="mw" filter="url(#hmw)">${s}</g>`;
  for (let i = 0; i < 130; i++) {
    for (const k of [-390, 0, 390]) {
      const r = 0.35 + noise(i, 7) * 0.7;
      const op = f1((0.3 + 0.45 * noise(i, 9) + 0.08 * Math.sin(i)) * 100) / 100;
      s += ell(k + i * 3 + noise(i, 8) * 3, noise(i, 3) * 225, r, r, '#e7e5f4', op);
    }
  }
  return `<g class="sky-night"><g class="cel">${s}</g><g class="moon">${ell(306, 56, 16, 16, '#d3dfeb', 0.84)}${ell(301, 51, 15, 15, '#1d2841')}</g></g>`;
}

function ranch() {
  let s = nightSky();
  ['var(--h0)', 'var(--h1)', 'var(--h2)', 'var(--h3)'].forEach((fill, r) => {
    let d = 'M-85 330';
    for (let i = -4; i <= 14; i++) d += `L${i * 35} ${f1(147 + r * 30 + noise(i, r + 17) * 36)}`;
    s += `<path d="${d}L475 330Z" fill="${fill}"/>`;
  });
  s += '<path class="gd" d="M-60 258Q165 228 450 268L450 330L-60 330Z"/>';
  for (let i = -1; i <= 2; i++) {
    const x = i * 160;
    s += `<path d="M${x + 130} 258Q${x + 40} 430 ${x + 180} 640L${x + 226} 640Q${x + 62} 438 ${x + 145} 258Z" fill="var(--lw)" opacity=".18"/>`;
    s += `<path d="M${x} 277Q${x - 35} 395 ${x + 130} 520L${x + 55} 566Q${x - 55} 389 ${x - 30} 290Z" fill="var(--sh)" opacity=".12"/>`;
  }
  for (let i = -152; i <= 1650; i++) {
    const y = 270 + noise(i, 19) * 370;
    if (y < 330) s += ell(Math.floor(i / 19) * 5 + noise(i, 8) * 5, y, 0.3 + noise(i, 2) * 0.7, 0.3, 'var(--st)', 0.13);
  }
  s += '<path d="M153 243L180 219L210 242L210 279L153 279Z" fill="var(--bn)"/><path d="M148 245L180 215L216 243L209 246L180 224L155 248Z" fill="var(--rf)"/>';
  s += rect(175, 252, 14, 27, 'var(--dr)') + rect(175, 235, 9, 9, 'var(--wn)', 0.8);
  for (const tile of [-1, 0, 1]) {
    for (const [tx, ty, sc] of [[7, 225, 1], [365, 228, 1.1], [238, 258, 0.5], [326, 262, 0.38]]) {
      const x = tile * 390 + tx;
      if (x < -60 || x > 450) continue;
      s += rect(x - 2 * sc, ty - 8 * sc, 4 * sc, 45 * sc, 'var(--tk)');
      const g = ['', '', '', ''];
      const lift = [0, 0, 0, 0];
      for (let i = 0; i < 22; i++) {
        const dx = (noise(i, 20) - 0.5) * 48 * sc;
        const dy = (noise(i, 7) - 0.5) * 35 * sc;
        g[i % 4] += ell(x + dx, ty + dy, 9 * sc, 11 * sc, i % 3 === 0 ? 'var(--l1)' : 'var(--l2)', 0.9) +
          ell(x + dx - 2 * sc, ty + dy - 3 * sc, 5 * sc, 4 * sc, 'var(--lh)', 0.1);
        lift[i % 4] += (1.1 - (dy / (35 * sc)) * 0.35) / 6;
      }
      g.forEach((c, k) => {
        s += `<g class="cn" data-a="${f1(anchor(x) + k * 0.5 + 0.35)}" data-l="${f1(sc * lift[k] * 100) / 100}">${c}</g>`;
      });
    }
  }
  for (let i = -2; i <= 9; i++) {
    s += rect(i * 52, 249, 6, 44, 'var(--fp)') + rect(i * 52 + 1, 249, 1.4, 44, 'var(--fh)', 0.5);
  }
  for (const dy of [4, 22]) {
    s += rect(-60, 256 + dy, 510, 5, 'var(--fr)') + rect(-60, 256 + dy, 510, 1.3, 'var(--fl)', 0.8);
  }
  for (let i = -5; i <= 48; i++) {
    const x = i * 9;
    const y = 298 + noise(i, 43) * 24;
    let b = '';
    for (let k = 0; k < 3; k++) {
      b += `M${x + 2 * k} ${f1(y)}Q${x + 2 * k - 1} ${f1(y - 5)} ${x + 2 * k - 3} ${f1(y - 8 - noise(i, 4) * 4)}`;
    }
    s += `<path class="gt" data-x="${x}" data-y="${f1(y)}" d="${b}"/>`;
  }
  return s + '<rect class="wa" width="390" height="320"/>';
}

const DEFS_SVG = nodes(
  '<svg class="hdefs" aria-hidden="true"><defs>' +
  '<linearGradient id="hgr" gradientUnits="userSpaceOnUse" x1="0" y1="250" x2="0" y2="640"><stop offset="0" stop-color="#bcc17b"/><stop offset=".5" stop-color="#8e9c58"/><stop offset="1" stop-color="#485e3b"/></linearGradient>' +
  '<linearGradient id="hgrn" gradientUnits="userSpaceOnUse" x1="0" y1="250" x2="0" y2="640"><stop offset="0" stop-color="#63746a"/><stop offset=".5" stop-color="#415d55"/><stop offset="1" stop-color="#273f3e"/></linearGradient>' +
  '<linearGradient id="hwd" gradientUnits="userSpaceOnUse" x1="0" y1="0" x2="195" y2="500"><stop offset="0" stop-color="#ffeeab" stop-opacity=".03"/><stop offset="1" stop-color="#ffeeab" stop-opacity="0"/></linearGradient>' +
  '<linearGradient id="hwn" gradientUnits="userSpaceOnUse" x1="390" y1="0" x2="195" y2="500"><stop offset="0" stop-color="#bbcfe4" stop-opacity=".03"/><stop offset="1" stop-color="#bbcfe4" stop-opacity="0"/></linearGradient>' +
  '<filter id="hmw" x="-50%" y="-50%" width="200%" height="200%"><feGaussianBlur stdDeviation="6"/></filter>' +
  '</defs></svg>'
)[0];
const defs = DEFS_SVG.firstElementChild;
document.body.prepend(DEFS_SVG);

const S = document.createElement('div');
S.id = 'scene';
S.hidden = true;
S.append(...nodes(
  '<div class="hpages"><section class="hp">' +
  '<div class="hs"><p><b></b> <span class="n"></span></p><p class="sum"></p>' +
  '<button type="button" class="hrm" hidden><span></span></button></div>' +
  '<div class="hn"></div>' +
  `<div class="hr"><div class="hc">${clouds()}</div><svg class="rsn" aria-hidden="true"></svg><div class="fog"></div>` +
  '<button type="button" class="hnv hpv" aria-label="previous repo"><span>‹</span></button>' +
  '<button type="button" class="hnv hnx" aria-label="next repo"><span>›</span></button></div>' +
  '<p class="hdt"></p><div class="hb"></div>' +
  '</section></div><div class="hrain"></div><div class="hflash"></div><p class="hcap"></p><div class="hq" hidden></div>'
));
document.body.append(S);

const q = (sel) => S.querySelector(sel);
const P = q('.hp');
const HR = q('.hr');
const HB = q('.hb');
const HQ = q('.hq');
const rain = q('.hrain');
const flash = q('.hflash');
const still = matchMedia('(prefers-reduced-motion: reduce)');
const LIGHTS = ['auto', 'day', 'night'];
const LIGHT_ICON = { auto: 'A', day: '☀', night: '☾' };
const FK_COLORS = ['fk-g', 'fk-c', 'fk-p', 'fk-a', 'fk-l'];

let light = LIGHTS.includes(localStorage.getItem('drover.scene-light')) ? localStorage.getItem('drover.scene-light') : 'auto';
let atRepo = localStorage.getItem('drover.scene-repo') || '';
// Which repos the switcher pages through: 'active' (unpaused only, the default) or 'all'
let repoMode = localStorage.getItem('drover.scene-repos') === 'all' ? 'all' : 'active';
let on = false;
let builtKey = '';
let madeTheme = null;
let palKeys = [];
let wind = 0.2;
let storm = false;
let trees = [];
let cel = [];
let grass = [];
let walk = [];
let cw = 1560;
let raf = 0;
let lastMs = 0;
let drift = 0;
let celx = 0;
let flashAt = -99;
let nextFlash = 0;
let latestCtx = null;

const rawBackdrops = new Map();
const BACKDROP_RETRY_MS = 30000;
function getBackdrop(pack, fetchFn = fetch) {
  if (pack === 'farm' || pack === 'terminal') return '';
  if (!rawBackdrops.has(pack)) {
    rawBackdrops.set(pack, '');
    // A 404 means the pack ships no backdrop: cache that. A network or server failure is
    // forgotten after a pause so a later draw fetches again instead of keeping the fallback forever.
    Promise.resolve()
      .then(() => fetchFn(`/packs/${pack}/scene.svg`))
      .then((r) => {
        if (r.ok) return r.text();
        if (r.status === 404) return '';
        throw new Error(`HTTP ${r.status}`);
      })
      .then((svg) => {
        rawBackdrops.set(pack, /^\s*<svg[\s>]/.test(svg) ? svg : '');
        if (svg && on && latestCtx) drawScene();
      }, () => {
        setTimeout(() => rawBackdrops.delete(pack), BACKDROP_RETRY_MS);
      });
  }
  return rawBackdrops.get(pack) || '';
}

function hashStr(s) {
  return [...String(s)].reduce((h, c) => (h * 31 + c.charCodeAt(0)) >>> 0, 7);
}

function indoor(theme) {
  return ['heat', 'light'].includes(String(theme?.load_scene?.kind || ''));
}

function nightNow(theme) {
  if (indoor(theme)) return false;
  if (light === 'night') return true;
  if (light === 'day') return false;
  const h = new Date().getHours();
  return h < 7 || h >= 19;
}

function buildSymbols(theme) {
  if (madeTheme === theme) return;
  madeTheme = theme;
  palKeys.forEach((k) => S.style.removeProperty(k));
  const palette = theme?.scene?.palette || {};
  palKeys = Object.keys(palette);
  Object.entries(palette).forEach(([k, v]) => S.style.setProperty(k, String(v)));
  defs.querySelectorAll('symbol').forEach((el) => el.remove());

  const addSym = (id, spriteId) => {
    if (!spriteId) return;
    const src = document.getElementById(String(spriteId));
    if (!src) return;
    const g = src.cloneNode(true);
    const sym = document.createElementNS(NS, 'symbol');
    sym.id = id;
    sym.setAttribute('viewBox', g.getAttribute('data-box') || '0 0 132 100');
    g.removeAttribute('id');
    sym.append(g);
    sym.querySelectorAll('.leg').forEach((l) => {
      const a = l.style.getPropertyValue('--a') || '0deg';
      const sign = /leg-(nf|fh)/.test(l.getAttribute('class') || '') ? 1 : -1;
      l.setAttribute('style', `transform-box:fill-box;transform-origin:50% 0;transform:rotate(calc(${a} + ${sign} * var(--gait, 0deg)))`);
    });
    sym.querySelectorAll('[fill="var(--m)"],[stroke="var(--m)"]').forEach((m) => {
      m.setAttribute('style', 'transform-box:fill-box;transform-origin:100% 100%;transform:skewX(var(--mane, 0deg))');
    });
    defs.append(sym);
  };

  Object.entries(theme?.actions || {}).forEach(([act, sid]) => addSym(`sa-${act}`, sid));
  addSym('srail', theme?.rail?.item);
  addSym('srail-n', theme?.rail?.needs);
  addSym('sload', theme?.loading);
  addSym('sfan', theme?.load_scene?.fan);
  addSym('sm-fail', theme?.moments?.fail?.sprite);
}

function orderedRepos(ctx, mode = repoMode) {
  const all = ctx?.repos || [];
  // 'active' pages only active repos (see isActiveRepo), falling back to every repo when none is active
  const live = all.filter((r) => isActiveRepo(r, ctx?.asks));
  const pick = mode === 'all' || !live.length ? all : live;
  // Unpaused first, then most in flight, then most queued, then by name
  return [...pick].sort((a, b) => {
    if (a.paused !== b.paused) return a.paused ? 1 : -1;
    if (b.in_flight !== a.in_flight) return b.in_flight - a.in_flight;
    if (b.queued !== a.queued) return b.queued - a.queued;
    return a.name.localeCompare(b.name);
  });
}

/** Scene chrome pill: `[active N]` / `[all M]`, or null when there is nothing to toggle (all or none active). */
function repoModePill(ctx, mode = repoMode) {
  const all = ctx?.repos || [];
  const total = all.length;
  const live = all.filter((r) => isActiveRepo(r, ctx?.asks)).length;
  if (!live || live === total) return null;
  return mode === 'all' ? { mode, label: `all ${total}`, next: 'active' } : { mode, label: `active ${live}`, next: 'all' };
}

/** A repo counts as active when it is unpaused, still has lanes in flight, or has open asks. */
function isActiveRepo(r, asks) {
  return !r.paused || r.in_flight > 0 || (asks || []).some((a) => a.repo === r.name);
}

function activeIndex(repos) {
  if (!repos.length) return 0;
  const idx = repos.findIndex((r) => r.name === atRepo);
  return idx >= 0 ? idx : 0;
}

function lookStyle(theme, key) {
  const looks = Array.isArray(theme?.looks) ? theme.looks : [];
  if (!looks.length) return '--c:#c89a56;--d:#a37a3c;--m:#e8dcc0;--b:#efe7dc';
  const obj = looks[hashStr(key) % looks.length] || {};
  return Object.entries(obj).map(([k, v]) => `${k}:${v}`).join(';');
}

function roleToAct(lane) {
  const st = String(lane.state || '');
  if (!['starting', 'running', 'working'].includes(st)) return 'idle';
  const role = String(lane.role || 'impl');
  if (role === 'review' || role === 'rev') return 'review';
  if (role === 'fix') return 'fix';
  if (role === 'verify') return 'verify';
  return 'code';
}

function buildTiles(idx, repos, pack, theme) {
  const svg = getBackdrop(pack);
  const v = /viewBox="0 0 ([\d.]+) ([\d.]+)"/.exec(svg);
  const [vw, vh] = v ? [+v[1], +v[2]] : [390, 320];
  const y0 = v ? 0 : 130;
  const h = vh - y0;
  HR.style.setProperty('--ar', String(f1((h / vw) * 1000) / 1000));
  if (!HR.clientWidth || !HR.clientHeight) return;
  const n = 2 * Math.ceil(((HR.clientWidth * h) / vw / HR.clientHeight - 1) / 2) + 1;
  const mid = (n - 1) / 2;
  const line = Boolean(theme?.scene?.line);
  const key = `${pack}:${n}:${Boolean(v)}:${line ? idx : ''}`;
  const z = HR.clientHeight / 320;
  const c = q('.hc');
  cw = Math.max(1560 * z, HR.clientWidth + 780 * z);
  Object.assign(c.style, { width: `${cw}px`, height: `${320 * z}px` });
  if (key === builtKey) return;
  builtKey = key;

  const body = v ? svg.replace(/^[\s\S]*?<svg[^>]*>|<\/svg>\s*$/g, '') : ranch();
  let s = '';
  for (let k = -mid; k <= mid; k++) {
    const f = line && repos.length ? repos[(((idx + k) % repos.length) + repos.length) % repos.length] : null;
    const fk = f ? FK_COLORS[hashStr(f.name) % FK_COLORS.length] : 'fk-g';
    s += `<svg x="${k * vw}" width="${vw}" height="${vh}" viewBox="0 0 ${vw} ${vh}"${k ? '' : ' class="t0"'}${f ? ` style="--fk:var(--${fk})"` : ''}>` +
      (v || k % 2 === 0 ? body : `<g transform="matrix(-1 0 0 1 ${vw} 0)">${body}</g>`) + '</svg>';
  }
  const r = nodes(
    `<svg class="rsn" viewBox="${-mid * vw} ${y0} ${n * vw} ${h}" preserveAspectRatio="xMidYMin slice"${v ? ' shape-rendering="crispEdges"' : ''} aria-hidden="true">${s}</svg>`
  )[0];
  if (r) q('.rsn').replaceWith(r);
  trees = [...HR.querySelectorAll('.cn')].map((g) => [g, +(g.dataset.a || 0), +(g.dataset.l || 0)]);
  cel = [...HR.querySelectorAll('.cel')];
  grass = [...HR.querySelectorAll('.gt')].map((g) => [g, +(g.dataset.x || 0), +(g.dataset.y || 0)]);
}

function updateLamp(theme) {
  const isNight = nightNow(theme);
  S.classList.toggle('night', isNight);
  const lb = document.getElementById('hlt');
  if (!lb) return;
  lb.hidden = !on || indoor(theme);
  lb.innerHTML = `<span>${LIGHT_ICON[light]}</span>`;
  lb.setAttribute('aria-label', `scene light: ${light}${light === 'auto' ? ` (${isNight ? 'night' : 'day'} now)` : ''}`);
}

function drawScene() {
  if (!latestCtx) return;
  const { pack, theme, lanes, queue, asks, issues } = latestCtx;
  buildSymbols(theme);
  const repos = orderedRepos(latestCtx);
  const idx = activeIndex(repos);
  const repo = repos[idx] || { name: 'drover', paused: false, in_flight: 0, configured_cap: 4, queued: 0 };
  if (!atRepo && repo.name) atRepo = repo.name;

  const repoLanes = lanes.filter((l) => l.repo === repo.name && ['starting', 'running', 'working', 'blocked', 'waiting-approval', 'rate-limited'].includes(l.state));
  const repoQueue = queue.filter((qItem) => qItem.repo === repo.name);
  const repoAsks = asks.filter((a) => a.repo === repo.name);
  const repoOpenCount = issues.filter((it) => it.repo === repo.name).length;

  const loadLevel = repoAsks.length > 0 ? 'held' : repoLanes.length > 0 ? 'busy' : 'calm';
  const kind = String(theme?.load_scene?.kind || '');
  const wx = theme?.scene?.weather !== false;
  wind = loadLevel === 'held' ? 0.85 : loadLevel === 'busy' ? 0.45 : 0.18;
  storm = wx && repoAsks.length > 0;

  const toggles = [
    ['storm', storm],
    ['fog1', wx && repo.paused],
    ['fog2', false],
    ['gust', wind >= 0.5],
    ['night', nightNow(theme)],
    ['one', repos.length < 2],
  ];
  for (const k of ['heat', 'light', 'sign']) {
    toggles.push([k, k === kind]);
    for (const lv of ['calm', 'busy', 'held']) {
      toggles.push([`${k}-${lv}`, k === kind && lv === loadLevel]);
    }
  }
  toggles.forEach(([k, v]) => S.classList.toggle(k, v));
  if (!storm || still.matches) S.style.setProperty('--mane', '0deg');
  updateLamp(theme);

  const fk = FK_COLORS[hashStr(repo.name) % FK_COLORS.length];
  P.style.setProperty('--fk', `var(--${fk})`);

  const words = theme?.words || {};
  const workingWord = words.working || 'working';
  const queuedWord = words.queued || 'queued';
  const crittersWord = words.horses || 'lanes';

  q('.hs b').textContent = repo.name;
  q('.hs .n').textContent = `· ${repoLanes.length} here`;
  const pill = repoModePill(latestCtx);
  const pillBtn = q('.hrm');
  pillBtn.hidden = !pill;
  if (pill) {
    pillBtn.firstElementChild.textContent = pill.label;
    pillBtn.setAttribute('aria-label', `scene repos: ${pill.label}; show ${pill.next}`);
  }
  q('.sum').textContent = `${repo.paused ? 'paused' : 'active'} · ${repo.in_flight}/${repo.configured_cap} in flight · ${repoQueue.length} queued · ${repoOpenCount} open`;

  // Needs-you ask cards inside scene: the same interactive v1 cards as #cards (app.js renders them)
  const hn = q('.hn');
  if (latestCtx.renderAsks) latestCtx.renderAsks(hn, repoAsks);
  else hn.replaceChildren();

  // Pagination dots
  const hdt = q('.hdt');
  hdt.replaceChildren(...repos.map((r, k) => {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.setAttribute('aria-label', r.name);
    btn.toggleAttribute('aria-current', k === idx);
    btn.addEventListener('click', () => go(k));
    return btn;
  }));

  // Bands: working lanes + queued items at the gate
  const hasSym = (id) => Boolean(document.getElementById(id));
  const laneBtn = (l) => {
    const act = roleToAct(l);
    const working = ['starting', 'running', 'working'].includes(l.state);
    const symId = hasSym(`sa-${act}`) ? `sa-${act}` : (hasSym('sa-code') ? 'sa-code' : 'sload');
    const label = l.issue ? `#${l.issue}` : l.name;
    const sub = `${l.role || 'impl'} · ${l.state}`;
    return `<button type="button" class="hh ${working ? 'working' : 'idle'}" data-scene-lane="${esc(l.name)}">
      <svg viewBox="0 0 132 100" style="${esc(lookStyle(theme, l.name))}"><use href="#${esc(symId)}"/></svg>
      <span class="hl"><b>${esc(label)}</b><span><i class="${working ? 'g' : 'm'}">${esc(sub)}</i></span></span>
    </button>`;
  };

  const railSym = hasSym('srail') ? 'srail' : 'sa-idle';
  const queueBtn = (qi) => {
    const blocked = qi.waiting && qi.waiting.startsWith('blocked');
    return `<button type="button" class="hqh${blocked ? ' n' : ''}" data-scene-issue="${esc(qi.issue)}" data-scene-repo="${esc(qi.repo)}">
      <svg viewBox="0 0 132 100"><use href="#${esc(railSym)}"/></svg>
      <span>#${esc(qi.issue)}${blocked ? `<br><i class="r">${esc(qi.waiting)}</i>` : ''}</span>
    </button>`;
  };

  let bandsHtml = '';
  if (repoLanes.length) {
    bandsHtml += `<div class="band b-working"><h4>${esc(workingWord)} <span>${repoLanes.length}</span></h4><div class="field">${repoLanes.map(laneBtn).join('')}</div></div>`;
  }
  if (repoQueue.length) {
    bandsHtml += `<div class="band b-queued"><h4>${esc(queuedWord)} <span>${repoQueue.length}</span></h4><div class="gate">${repoQueue.slice(0, 24).map(queueBtn).join('')}</div></div>`;
  }
  if (!bandsHtml) {
    bandsHtml = `<p class="empty">no ${esc(crittersWord)} in ${esc(repo.name)} · ${repo.paused ? 'repo paused' : 'queue idle'}</p>`;
  }

  const scrollY = P.scrollTop;
  HB.innerHTML = bandsHtml;
  P.scrollTop = scrollY;
  const maxW = Math.min(520, Math.max(320, ...[...HB.querySelectorAll('.hl > *')].map((x) => x.scrollWidth + 20)));
  HB.style.setProperty('--cw', `${maxW}px`);

  walk = [...S.querySelectorAll('.hh.working > svg, .ldg > svg')];
  q('.hcap').textContent = `${pack} · ${repos.filter((r) => !r.paused).length}/${repos.length} active · ${lanes.filter((l) => ['starting', 'running', 'working'].includes(l.state)).length} live`;

  buildTiles(idx, repos, pack, theme);
  startAnim();
}

function go(k) {
  if (!latestCtx) return;
  const repos = orderedRepos(latestCtx);
  const n = repos.length;
  if (!n) return;
  atRepo = repos[((k % n) + n) % n].name;
  localStorage.setItem('drover.scene-repo', atRepo);
  P.scrollTop = 0;
  builtKey = '';
  drawScene();
}

function frame(ms) {
  raf = 0;
  if (!on || document.hidden || still.matches) return;
  const t = ms / 1000;
  const dt = Math.min(0.1, t - (lastMs || t));
  const m = 1 + 2 * wind;
  lastMs = t;
  drift = (drift + dt * 2.4 * m) % 780;
  celx = (celx + dt * 0.7) % 390;

  for (const [g, a, l] of trees) {
    g.setAttribute('transform', `translate(${f1(sway(t, a, WIND.canopy * l * m))} ${f1(sway(t, a + 1.9, 0.5 * l * m))})`);
  }
  for (const [g, x, y] of grass) {
    const b = bend(t, x, WIND.grass * m) / 10;
    g.setAttribute('transform', `matrix(1 0 ${-b.toFixed(3)} 1 ${(b * y).toFixed(2)} 0)`);
  }
  if (S.classList.contains('night')) {
    cel.forEach((c) => c.setAttribute('transform', `translate(${celx.toFixed(2)} 0)`));
  }
  q('.hc').style.transform = `translateX(${(((drift - 780) / 1560) * cw).toFixed(1)}px)`;

  walk.forEach((s, i) => {
    const g = Math.sin((t * Math.PI) / 0.4 + i * 1.3);
    s.style.setProperty('--gait', `${(g * 16).toFixed(1)}deg`);
    s.style.transform = `translate(${(Math.sin(t * 0.5 + i * 2.1) * 10).toFixed(1)}px, ${(-Math.abs(g) * 1.5).toFixed(1)}px)`;
  });

  if (storm) {
    S.style.setProperty('--mane', `${(-12 - 6 * Math.sin(t * 3.1)).toFixed(1)}deg`);
    rain.style.transform = `translate(${(-(t * 90) % 60).toFixed(1)}px, ${((t * 520) % 60).toFixed(1)}px)`;
    if (t >= nextFlash) {
      flashAt = t;
      nextFlash = t + 20 + Math.random() * 25;
    }
    flash.style.opacity = Math.max(0, 0.7 - (t - flashAt) * 3.5).toFixed(2);
  }
  raf = requestAnimationFrame(frame);
}

function startAnim() {
  if (raf || !on || document.hidden || still.matches) return;
  lastMs = 0;
  nextFlash = performance.now() / 1000 + 4;
  raf = requestAnimationFrame(frame);
}

// Interactions: prev/next, tap lane/issue/ask, keyboard arrows, swipe/wheel
let swipe = null;
let swipedAt = -Infinity;
const SWIPE_CLICK_MS = 400;
let wheelAt = 0;
let wheelX = 0;
let wheelDone = false;

S.addEventListener('click', (e) => {
  // The click a swipe's own pointerup fires is swallowed; a later tap is never eaten by a stale flag.
  if (e.timeStamp - swipedAt < SWIPE_CLICK_MS) { swipedAt = -Infinity; e.stopPropagation(); return; }
  const t = e.target instanceof Element ? e.target : null;
  if (!t) return;
  if (t.closest('.hnv')) {
    const repos = orderedRepos(latestCtx);
    return go(activeIndex(repos) + (t.closest('.hnx') ? 1 : -1));
  }
  if (t.closest('.hrm')) {
    repoMode = repoMode === 'all' ? 'active' : 'all';
    localStorage.setItem('drover.scene-repos', repoMode);
    P.scrollTop = 0;
    builtKey = '';
    drawScene();
    return;
  }
  if (t.closest('.hq')) { HQ.hidden = true; return; }
  if (t.closest('.hn')) return;
  const laneEl = t.closest('[data-scene-lane]');
  if (laneEl && latestCtx?.onLane) return latestCtx.onLane(laneEl.dataset.sceneLane);
  const issEl = t.closest('[data-scene-issue]');
  if (issEl && latestCtx?.onIssue) {
    return latestCtx.onIssue(issEl.dataset.sceneRepo, Number(issEl.dataset.sceneIssue));
  }
});

document.addEventListener('keydown', (e) => {
  if (!on || H.classList.contains('sheet') || e.altKey || e.ctrlKey || e.metaKey) return;
  // An open modal over the scene (the mockup lightbox) owns the arrows: they step its images, not the repo.
  if (document.querySelector('[aria-modal="true"]')) return;
  if (e.target instanceof Element && e.target.closest('input, textarea, select')) return;
  const k = e.key === 'ArrowLeft' ? -1 : e.key === 'ArrowRight' ? 1 : 0;
  if (k && latestCtx) {
    e.preventDefault();
    go(activeIndex(orderedRepos(latestCtx)) + k);
  }
});

P.addEventListener('wheel', (e) => {
  const x = e.deltaX || (e.shiftKey ? e.deltaY : 0);
  const y = e.deltaX ? e.deltaY : e.shiftKey ? 0 : e.deltaY;
  if (Math.abs(x) <= Math.abs(y) || !latestCtx) return;
  e.preventDefault();
  if (e.timeStamp - wheelAt > 300) { wheelX = 0; wheelDone = false; }
  wheelAt = e.timeStamp;
  wheelX += x;
  if (!wheelDone && Math.abs(wheelX) > 40) {
    wheelDone = true;
    go(activeIndex(orderedRepos(latestCtx)) + Math.sign(wheelX));
  }
}, { passive: false });

P.addEventListener('pointerdown', (e) => {
  swipe = e.button === 0 ? { x: e.clientX, id: e.pointerId } : null;
  swipedAt = -Infinity;
});
P.addEventListener('pointermove', (e) => {
  if (!swipe || e.pointerId !== swipe.id) return;
  const dx = Math.abs(e.clientX - swipe.x);
  if (dx >= 8 && !S.classList.contains('drag')) { S.classList.add('drag'); getSelection()?.removeAllRanges(); }
});
P.addEventListener('pointerup', (e) => {
  const dx = swipe && e.pointerId === swipe.id ? e.clientX - swipe.x : 0;
  swipe = null;
  S.classList.remove('drag');
  if (Math.abs(dx) > 40 && latestCtx) {
    swipedAt = e.timeStamp;
    go(activeIndex(orderedRepos(latestCtx)) - Math.sign(dx));
  }
});
P.addEventListener('pointercancel', () => { swipe = null; S.classList.remove('drag'); });

document.addEventListener('visibilitychange', () => {
  startAnim();
  if (latestCtx) updateLamp(latestCtx.theme);
});
window.addEventListener('resize', () => {
  if (on && latestCtx) {
    const repos = orderedRepos(latestCtx);
    builtKey = '';
    buildTiles(activeIndex(repos), repos, latestCtx.pack, latestCtx.theme);
  }
});

const lightBtn = document.getElementById('hlt');
if (lightBtn) {
  lightBtn.addEventListener('click', () => {
    light = LIGHTS[(LIGHTS.indexOf(light) + 1) % LIGHTS.length];
    localStorage.setItem('drover.scene-light', light);
    if (latestCtx) updateLamp(latestCtx.theme);
  });
}

export function updateScene(ctx) {
  latestCtx = ctx;
  if (on) {
    builtKey = '';
    drawScene();
  } else {
    updateLamp(ctx.theme);
  }
}

export function setSceneOpen(v) {
  const was = on;
  on = Boolean(v);
  if (on === was) return;
  S.hidden = !on;
  HQ.hidden = true;
  if (on && latestCtx) {
    builtKey = '';
    drawScene();
  } else if (latestCtx) {
    updateLamp(latestCtx.theme);
  }
}
