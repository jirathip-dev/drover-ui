// Drover UI — authentic terminal theme + full-screen animated v1 Scene (zero Blocks, no Threads tab)
import { updateScene, setSceneOpen } from '/scene.js?v=10';
import { createBuildWatcher, probeFingerprint } from '/build.js?v=2';
import { pushSupported, pushStatus, enablePush, disablePush, pushLabel } from '/push.js?v=3';
const $ = (s) => document.querySelector(s);
const H = document.documentElement;

const SCHEMES = [
  { id: 'clean-dark', label: 'Clean dark (default)', file: 'clean.json', mode: 'dark' },
  { id: 'clean-light', label: 'Clean light', file: 'clean.json', mode: 'light' },
  { id: 'farm', label: 'Farm dark', file: 'farm.json' },
  { id: 'farm-light', label: 'Farm light', file: 'farm-light.json' },
  { id: 'bush-dark', label: 'Bush dark', file: 'bush-dark.json' },
  { id: 'bush-light', label: 'Bush light', file: 'bush-light.json' },
  { id: 'garden-dark', label: 'Garden dark', file: 'garden-dark.json' },
  { id: 'garden-light', label: 'Garden light', file: 'garden-light.json' },
  { id: 'kitchen', label: 'Kitchen dark', file: 'kitchen.json' },
  { id: 'kitchen-light', label: 'Kitchen light', file: 'kitchen-light.json' },
  { id: 'github-dark', label: 'GitHub dark', file: 'github-dark.json' },
  { id: 'dracula', label: 'Dracula', file: 'dracula.json' },
  { id: 'gruvbox', label: 'Gruvbox', file: 'gruvbox.json' },
  { id: 'nord', label: 'Nord', file: 'nord.json' },
  { id: 'solarized-dark', label: 'Solarized dark', file: 'solarized-dark.json' },
  { id: 'paper', label: 'Paper', file: 'paper.json' },
];

const PACKS = ['farm', 'bush', 'garden', 'kitchen', 'terminal'];

const state = {
  tab: (location.hash.replace(/^#/, '') || localStorage.getItem('drover.tab') || 'queue'),
  scheme: localStorage.getItem('drover.scheme') || 'clean-dark',
  pack: localStorage.getItem('drover.pack') || 'farm',
  sceneOpen: sceneOpenAt(location.search, localStorage.getItem('drover.scene')),
  reposExpanded: localStorage.getItem('drover.repos-expanded') === '1',
  themeJson: null,
  status: null,
  stats: null,
  issues: [],
  queue: [],
  events: [],
  lanes: [],
  lastUpdate: 0,
  live: 'wait',
  queueFilter: 'all',
  repoFilter: '',
  search: '',
  issueLimit: 80,
  eventFilter: 'all',
  // Logbook history beyond the live window: `key` is the filter+repo it was paged for, `limit` the fallback window.
  log: { key: '', events: [], done: false, busy: false, limit: 0 },
  // What this drover honours on /api/v1/events (null until a page shows it).
  eventCaps: { kind: null, before: null },
  epicGroup: localStorage.getItem('drover.epic-group') !== '0',
  dagMode: localStorage.getItem('drover.dag') || '',
  dagFocus: '',
  epicCollapsed: (() => {
    try { return new Set(JSON.parse(localStorage.getItem('drover.epics-collapsed') || '[]')); } catch { return new Set(); }
  })(),
  closedIssues: [],
  closedAt: 0,
  setupRaw: null,
  setup: null,
  setupFilter: 'all',
  setupBusy: false,
  doneHours: (() => {
    const n = Number(localStorage.getItem('drover.done-hours'));
    return [24, 72, 168].includes(n) ? n : 24;
  })(),
  doneExpanded: localStorage.getItem('drover.done-expanded') === '1',
  recentDone: [],
  doneEvents: [],
  jobs: [],
  jobsStatus: 'idle',
  jobsError: '',
  jobsPausedExpanded: localStorage.getItem('drover.jobs-paused-expanded') === '1',
  jobRunning: new Set(),
  opsBusy: new Set(),
  extPrsExpanded: localStorage.getItem('drover.ext-prs-expanded') !== '0',
  prActionBusy: new Set(),
};

function esc(s) {
  return String(s ?? '').replace(/[&<>"']/g, (c) => ({
    '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;'
  }[c]));
}

function trunc(s, n) {
  const t = String(s ?? '');
  return t.length > n ? t.slice(0, n - 1) + '…' : t;
}

// ---- Lane transcript rendering: every untrusted string goes through esc() before any markup is added ----
const TOOL_STATUS = { completed: 'g', failed: 'r', pending: 'a', in_progress: 'a' };
const TOOL_END = /\((completed|failed|pending|in_progress)\)\s*$/;
const TOOL_SPAN = 24;
const CODE_KW = new Set(('if else elif for while do done then fi case esac in return function fn let const var mut pub use ' +
  'impl struct enum match import export from def class async await try catch except finally raise throw new ' +
  'true false null None True False nil self this type interface echo cd exit').split(' '));
const CODE_TOKEN = /(\/\/[^\n]*|#[^\n]*|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`|\b\d+(?:\.\d+)?\b|\b[A-Za-z_][\w]*\b)/g;

/** One code line → escaped HTML with spans for comments, strings, numbers and keywords. */
function codeLineHtml(line, lang = '') {
  const hashComments = !/^(js|javascript|ts|typescript|rust|rs|go|c|cpp|java|css|json)$/.test(lang);
  let out = '';
  let at = 0;
  for (const m of String(line).matchAll(CODE_TOKEN)) {
    const tok = m[0];
    let cls = '';
    const edge = m.index === 0 || /\s/.test(line[m.index - 1]);
    if (tok.startsWith('//')) cls = edge && !(lang && hashComments) ? 'tk-c' : '';
    else if (tok[0] === '#') cls = edge && hashComments ? 'tk-c' : '';
    else if (/^["'`]/.test(tok)) cls = 'tk-s';
    else if (/^\d/.test(tok)) cls = 'tk-n';
    else if (CODE_KW.has(tok)) cls = 'tk-k';
    if (!cls && (tok.startsWith('//') || tok[0] === '#')) continue; // not a comment here: leave it as plain text
    out += esc(line.slice(at, m.index)) + (cls ? `<span class="${cls}">${esc(tok)}</span>` : esc(tok));
    at = m.index + tok.length;
    if (cls === 'tk-c') break;
  }
  return out + esc(String(line).slice(at));
}

/** Inline markdown on one line: `code`, safe [links](https://…), and **bold**, escaping everything first. */
function inlineMd(text) {
  const linkRe = /\[([^\]\n]+)\]\((https?:\/\/[^\s)<>"]+)\)/g;
  return String(text).split(/(`[^`\n]+`)/).map((part, i) => {
    if (i % 2) return `<code>${esc(part.slice(1, -1))}</code>`;
    let out = '';
    let at = 0;
    for (const m of part.matchAll(linkRe)) {
      out += esc(part.slice(at, m.index)).replace(/\*\*([^*]+?)\*\*/g, '<b>$1</b>');
      out += `<a class="lnk" href="${esc(m[2])}" target="_blank" rel="noopener">${esc(m[1])}</a>`;
      at = m.index + m[0].length;
    }
    return out + esc(part.slice(at)).replace(/\*\*([^*]+?)\*\*/g, '<b>$1</b>');
  }).join('');
}

/** True when a tool title's first line leaves something open (heredoc, trailing `\\`, odd quote, unclosed bracket). */
function toolTitleContinues(line) {
  if (/<<-?\s*['"]?\w+/.test(line) || /\\$/.test(line)) return true;
  const n = (re) => (line.match(re) || []).length;
  return n(/'/g) % 2 === 1 || n(/"/g) % 2 === 1 || n(/\(/g) > n(/\)/g) || n(/\{/g) > n(/\}/g) || n(/\[/g) > n(/\]/g);
}

/**
 * `[tool] <title> (status)`, possibly with a multi-line title: { title, status, end } or null.
 * The look-ahead only runs when the first line leaves something open, so a status-less row never swallows later prose.
 */
function toolCall(lines, i) {
  if (!/^\[tool\] /.test(lines[i])) return null;
  const span = TOOL_END.test(lines[i]) || !toolTitleContinues(lines[i].slice(7)) ? 1 : TOOL_SPAN;
  for (let j = i; j < Math.min(lines.length, i + span); j++) {
    if (j > i && /^\[tool\] /.test(lines[j])) break;
    const m = TOOL_END.exec(lines[j]);
    if (m) {
      const title = lines.slice(i, j + 1).join('\n').slice(7).replace(TOOL_END, '').replace(/\s+$/, '');
      return { title, status: m[1], end: j };
    }
  }
  return { title: lines[i].slice(7), status: '', end: i };
}

function toolRowHtml(t) {
  const [first, ...rest] = t.title.split('\n');
  const chip = t.status ? `<i class="lt-st ${TOOL_STATUS[t.status]}">${esc(t.status.replace('_', ' '))}</i>` : '';
  const more = rest.length ? `<details><summary>+${rest.length} lines</summary><pre>${esc(rest.join('\n'))}</pre></details>` : '';
  return `<div class="lt-tool"><span class="lt-tt">${esc(first)}</span>${chip}${more}</div>`;
}

/** Render markdown lines (fenced code, optional [tool] rows, headings, lists, blockquotes, paragraphs) into HTML fragments. */
function renderMdBlocks(lines, start = 0, { tools = false } = {}) {
  const out = [];
  let i = start;
  let list = null;
  const flush = () => { if (list) { out.push(`<${list.tag}>${list.items.join('')}</${list.tag}>`); list = null; } };
  while (i < lines.length) {
    const line = lines[i];
    const fence = /^\s*```\s*([\w+.-]*)/.exec(line);
    if (fence) {
      flush();
      const lang = fence[1].toLowerCase();
      const code = [];
      i++;
      while (i < lines.length && !/^\s*```/.test(lines[i])) code.push(lines[i++]);
      i++;
      out.push(`<pre class="lt-code"${lang ? ` data-lang="${esc(lang)}"` : ''}><code>${code.map((l) => codeLineHtml(l, lang)).join('\n')}</code></pre>`);
      continue;
    }
    if (tools) {
      const tool = toolCall(lines, i);
      if (tool) {
        flush();
        out.push(toolRowHtml(tool));
        i = tool.end + 1;
        continue;
      }
    }
    const h = /^(#{1,6})\s+(.*)$/.exec(line);
    const li = /^\s*(?:([-*+])|(\d+)[.)])\s+(.*)$/.exec(line);
    if (!tools && /^\s*(?:---+|\*\*\*+)\s*$/.test(line)) {
      flush();
      out.push('<hr class="ev-hr">');
    } else if (h) {
      flush();
      out.push(`<p class="lt-h h${h[1].length}">${inlineMd(h[2])}</p>`);
    } else if (li) {
      const tag = li[1] ? 'ul' : 'ol';
      if (!list || list.tag !== tag) { flush(); list = { tag, items: [] }; }
      list.items.push(`<li>${inlineMd(li[3])}</li>`);
    } else if (/^>/.test(line)) {
      flush();
      out.push(`<blockquote>${inlineMd(line.replace(/^> ?/, ''))}</blockquote>`);
    } else if (!line.trim()) {
      flush();
      out.push('<p class="lt-gap"></p>');
    } else {
      flush();
      out.push(`<p>${inlineMd(line)}</p>`);
    }
    i++;
  }
  flush();
  return out.join('');
}

/**
 * Lane log tail → HTML: a leading `> ` prompt block collapsed behind `▸ prompt (N lines)`, markdown headings,
 * bullets, **bold**, `code`, fenced code with light highlighting, and `[tool] … (status)` rows with chips.
 */
function laneLogHtml(text) {
  const lines = String(text ?? '').replace(/\r\n?/g, '\n').replace(/\s+$/, '').split('\n');
  if (lines.length === 1 && !lines[0]) return '<div class="lane-log"><p class="m">(empty log)</p></div>';
  let prefix = '';
  let i = 0;
  // Leading prompt: quote lines (and blank lines between them) from the top
  let end = 0;
  for (let j = 0; j < lines.length; j++) {
    if (/^>/.test(lines[j])) end = j + 1;
    else if (lines[j].trim()) break;
  }
  if (end) {
    const body = lines.slice(0, end).map((l) => l.replace(/^> ?/, ''));
    const n = body.filter((l) => l.trim()).length;
    prefix = `<details class="lt-prompt"><summary><span class="lt-tw">▸</span> prompt (${n} line${n === 1 ? '' : 's'})</summary>` +
      `<div class="lt-q">${body.map((l) => `<p>${inlineMd(l) || '&nbsp;'}</p>`).join('')}</div></details>`;
    i = end;
  }
  return `<div class="lane-log">${prefix}${renderMdBlocks(lines, i, { tools: true })}</div>`;
}

/** Safe escaped markdown renderer for PR bodies, review findings, and ask questions. */
function mdHtml(text) {
  const clean = String(text ?? '').replace(/\r\n?/g, '\n').replace(/\s+$/, '');
  if (!clean.trim()) return '';
  return `<div class="ev-md lane-log">${renderMdBlocks(clean.split('\n'), 0, { tools: false })}</div>`;
}

/** Syntax-tinted unified diff renderer (`+`/`-`/`@@`/file headers) with safe escaping and line cap. */
function diffHtml(diffText, { maxLines = 1500 } = {}) {
  const clean = String(diffText ?? '').replace(/\r\n?/g, '\n').replace(/\s+$/, '');
  if (!clean.trim()) return '<p class="m">(empty diff)</p>';
  const all = clean.split('\n');
  let files = 0;
  let adds = 0;
  let dels = 0;
  let inHunk = false;
  const lineClasses = all.map((line) => {
    if (line.startsWith('diff --git ')) {
      files++;
      inHunk = false;
      return 'df-file';
    }
    if (line.startsWith('@@ ')) {
      inHunk = true;
      return 'df-hunk';
    }
    if (!inHunk && /^(index |new file |deleted file |old mode |new mode |rename |similarity |---[ \t]|\+\+\+[ \t]|Binary files )/.test(line)) {
      return 'df-meta';
    }
    if (line.startsWith('+')) {
      adds++;
      return 'df-add';
    }
    if (line.startsWith('-')) {
      dels++;
      return 'df-del';
    }
    return 'df-ctx';
  });
  if (!files && all.some((l) => l.startsWith('+++ '))) files = all.filter((l) => l.startsWith('+++ ')).length;
  const shown = all.slice(0, maxLines);
  const more = all.length - shown.length;
  const rows = shown.map((line, i) => `<div class="df-l ${lineClasses[i]}">${line ? esc(line) : '&nbsp;'}</div>`).join('');
  const statBits = [
    files ? `<span>${files} file${files === 1 ? '' : 's'}</span>` : '',
    `<span class="df-stat-add">+${adds}</span>`,
    `<span class="df-stat-del">-${dels}</span>`,
  ].filter(Boolean).join(' ');
  const truncNote = more > 0
    ? `<p class="m ev-diff-more">… ${more} more line${more === 1 ? '' : 's'} — open Diff ↗ for full diff</p>`
    : '';
  return `<div class="ev-diff" data-diff-rendered><div class="ev-diff-stat">${statBits}</div><div class="ev-diff-code" role="region" aria-label="unified diff">${rows}</div>${truncNote}</div>`;
}

// --- pure:begin (DOM-free helpers; scripts/ui.test.mjs imports this block directly)
const TABS = ['queue', 'events', 'lanes', 'jobs'];
const MOMENT_MS = 2400;
const MOMENT_WORD = { merged: 'merged', fail: 'fail', 'needs-you': 'needs' };

function queueKey(repo, issue) {
  return `${repo}#${issue}`;
}

/** The moment a queue entry is in now: merged, a FAIL verdict, waiting on the owner, else none. */
function queueMoment(q) {
  if (!q) return '';
  if (q.stage === 'merged') return 'merged';
  if (q.stage === 'waiting-ask') return 'needs-you';
  if (/^FAIL/.test(String(q.last_verdict || ''))) return 'fail';
  return '';
}

/** The moment a lane is in now: a failed or dead lane, else none. */
function laneMoment(l) {
  return /fail|dead|error|crash/i.test(String(l?.state || '')) ? 'fail' : '';
}

/** Row key → moment for every queue row, lane row and open ask right now. */
function momentSnapshot(queue = [], lanes = [], asks = []) {
  const now = new Map();
  for (const q of queue) now.set(queueKey(q.repo, q.issue), queueMoment(q));
  for (const a of asks) {
    if (a.issue == null) continue;
    const k = queueKey(a.repo, a.issue);
    if (!now.get(k)) now.set(k, 'needs-you');
  }
  for (const l of lanes) now.set(`lane:${l.name}`, laneMoment(l));
  return now;
}

/** Rows that arrived at a moment since `was` (none on the first snapshot, none for a moment already shown). */
function diffMoments(was, now) {
  if (!was) return [];
  const out = [];
  now.forEach((k, key) => { if (k && was.get(key) !== k) out.push({ key, k }); });
  return out;
}

/** Moments carried by events newer than `sinceSeq`: merges hop, FAIL verdicts shake, new asks pulse. */
function eventMoments(events = [], sinceSeq = null) {
  if (sinceSeq == null) return [];
  const out = [];
  for (const ev of events) {
    if (!(Number(ev.seq) > sinceSeq) || ev.issue == null) continue;
    const kind = String(ev.kind || '');
    const k = kind === 'merged' ? 'merged'
      : kind === 'verdict' && String(ev.data?.body || '').startsWith('FAIL') ? 'fail'
      : kind === 'ask-opened' || kind === 'needs-decision' ? 'needs-you'
      : '';
    if (k) out.push({ key: queueKey(ev.repo, ev.issue), k });
  }
  return out;
}

/** One entry per row key (last wins), so a row never plays two moments at once. */
function uniqueMoments(list) {
  return [...new Map(list.map((m) => [m.key, m])).values()];
}

/** The shortcut a keypress means: `1`-`4` tabs, `s` scene, `/` filter, `Esc` close; nothing while typing or with a modifier. */
function keyAction(e) {
  if (!e || e.altKey || e.ctrlKey || e.metaKey) return null;
  if (e.typing) return e.key === 'Escape' ? { type: 'blur' } : null;
  if (e.key === 'Escape') return { type: 'escape' };
  if (/^[1-9]$/.test(e.key)) {
    const tab = TABS[Number(e.key) - 1];
    return tab ? { type: 'tab', tab } : null;
  }
  if (e.key === 's' || e.key === 'S') return { type: 'scene' };
  if (e.key === '/') return { type: 'filter' };
  return null;
}

/** Whether the board boots into the Scene: `?scene=1` / `?scene=0` (the manifest's Scene shortcut) beat the stored choice. */
function sceneOpenAt(search, stored) {
  const v = new URLSearchParams(search || '').get('scene');
  return v === '1' || v === '0' ? v === '1' : stored === '1';
}

/** Whether a queue entry is still active (not merged or closed). */
function isActiveQueueItem(q) {
  const stage = String(q?.stage || 'queued').toLowerCase();
  return stage !== 'merged' && stage !== 'closed';
}

/** Active (non-merged, non-closed) queue entries. */
function activeQueueItems(queue) {
  return (Array.isArray(queue) ? queue : []).filter(isActiveQueueItem);
}

/** Whether queue entry `next` should replace `prev` for the same repo#issue (active beats merged/closed; newer wins ties). */
function preferQueueEntry(prev, next) {
  if (!prev) return true;
  const nextActive = isActiveQueueItem(next);
  const prevActive = isActiveQueueItem(prev);
  if (nextActive !== prevActive) return nextActive;
  return (epochSecs(next?.updated_at ?? next?.merged_at) ?? 0) >= (epochSecs(prev?.updated_at ?? prev?.merged_at) ?? 0);
}

/** Picks the best queue entry for `repo#issue`, preferring active over merged/closed (and newest on ties). */
function pickQueueEntry(queue, repo, issue) {
  const num = Number(issue);
  let best = null;
  for (const q of Array.isArray(queue) ? queue : []) {
    if (q?.repo === repo && Number(q?.issue) === num && preferQueueEntry(best, q)) best = q;
  }
  return best;
}

/** Map of `repo#issue` -> best queue entry (preferring active over merged/closed, newest on ties). */
function queueMapByKey(queue) {
  const byKey = new Map();
  for (const q of Array.isArray(queue) ? queue : []) {
    if (!q?.repo || q?.issue == null) continue;
    const key = queueKey(q.repo, q.issue);
    if (preferQueueEntry(byKey.get(key), q)) byKey.set(key, q);
  }
  return byKey;
}

/** Set of `repo#issue` keys across the entire queue (including merged/closed) for backlog exclusion. */
function queuedKeySet(queue) {
  const keys = new Set();
  for (const q of Array.isArray(queue) ? queue : []) {
    if (q?.repo && q?.issue != null) keys.add(queueKey(q.repo, q.issue));
  }
  return keys;
}

/** Which queue action buttons an issue sheet should offer. */
function issueSheetActions(q, it = {}) {
  const active = Boolean(q && isActiveQueueItem(q));
  const stage = String(q?.stage || it?.stage || 'queued').toLowerCase();
  const isTerminalStage = stage === 'merged' || stage === 'closed';
  const isClosedIssue = String(it?.state || 'open').toLowerCase() === 'closed';
  return {
    canQueueAct: active && !isClosedIssue,
    canRemove: active,
    canEnqueue: !q && !isClosedIssue && !isTerminalStage,
  };
}

/** The repo's active (non-merged, non-closed) queued issue numbers in queue order. */
function repoOrder(queue, repo) {
  return activeQueueItems(queue)
    .filter((q) => q.repo === repo)
    .sort((a, b) => (a.position ?? 0) - (b.position ?? 0) || a.issue - b.issue)
    .map((q) => Number(q.issue));
}

/** The repo's active queue order with `issue` moved to the front. */
function toTopOrder(queue, repo, issue) {
  return [Number(issue), ...repoOrder(queue, repo).filter((n) => n !== Number(issue))];
}

/** Blocker issue numbers from free text (`12, #14 15`), deduped and sorted; never the issue itself. */
function parseBlockers(text, self = null) {
  const nums = String(text ?? '').match(/\d+/g) || [];
  return [...new Set(nums.map(Number))]
    .filter((n) => n > 0 && n !== Number(self))
    .sort((a, b) => a - b);
}

const IN_PROGRESS_STAGES = ['architect', 'design', 'impl', 'checking', 'verify', 'review', 'fix', 'ready-to-merge', 'waiting-ask'];
// drover's own default (`default_max_rounds`), used only while the API leaves max_rounds out.
const DEFAULT_MAX_ROUNDS = 3;

function posInt(v) {
  const n = Number(v);
  return v != null && v !== '' && Number.isInteger(n) && n > 0 ? n : 0;
}

/** max_rounds for a queue entry: the entry's, else its repo's, else the fleet's, else drover's default. */
function maxRoundsFor(q, status) {
  const repo = (status?.repos || []).find((r) => r.name === q?.repo);
  return posInt(q?.max_rounds) || posInt(repo?.max_rounds) || posInt(status?.max_rounds) || DEFAULT_MAX_ROUNDS;
}

/** `{n, max, out}` for an active, fixing or escalated queue entry (`out` once rounds are spent), else null. */
function roundInfo(q, status) {
  if (!q || !IN_PROGRESS_STAGES.includes(q.stage || 'queued')) return null;
  const n = Math.max(0, Math.floor(Number(q.round) || 0));
  const max = maxRoundsFor(q, status);
  return { n, max, out: n >= max };
}

/**
 * `{n, max, out}` for the stage stepper's checks ↔ review loop once an entry has gone round more than once
 * (`round > 1`, or failed heads that sent it back), else null. Unlike roundInfo it holds for any stage, so a
 * merged or parked entry still shows how many rounds it took.
 */
function loopInfo(q, status) {
  if (!q) return null;
  const round = Math.max(0, Math.floor(Number(q.round) || 0));
  const failed = Array.isArray(q.failed_heads) ? q.failed_heads.length : 0;
  const n = Math.max(round, failed ? failed + 1 : 0);
  if (n < 2) return null;
  const max = maxRoundsFor(q, status);
  return { n, max, out: n >= max };
}

// One gatekeeper result line: `ok    core/docs   0.0s /  10s`, `cached core/rules (0.0s) / 5s`, `skip  core/pin  …`.
const GATE_LINE = /^(ok|cached|skip|warn|[A-Z]+)\s+([\w.-]+\/[\w./-]+)(?:\s+\(?(\d+(?:\.\d+)?)s\)?)?/;

function gateStatus(word) {
  if (word === 'skip') return 'skip';
  return word === 'ok' || word === 'cached' || word === 'warn' ? 'pass' : 'fail';
}

/**
 * Gate breakdown from a checks-pass / checks-fail event tail (the last lines of `./.gatekeeper/run check`).
 * The closing summary (`N gates passed …` / `N failed: a, b …`) wins over per-gate lines, which a long run
 * may have cut from the tail. A tail with no gatekeeper output gives total 0.
 */
function parseGates(tail) {
  const gates = [];
  let summary = '';
  for (const raw of String(tail ?? '').split('\n')) {
    const line = raw.trimEnd();
    const m = GATE_LINE.exec(line);
    if (m) {
      gates.push({ id: m[2], status: gateStatus(m[1]), cached: m[1] === 'cached', secs: m[3] != null ? Number(m[3]) : null });
    } else if (/^\d+ (gates passed|failed: )/.test(line)) {
      summary = line;
    }
  }
  const passedAll = /^(\d+) gates passed/.exec(summary);
  const failedList = /^\d+ failed: (.+?)(?: · |$)/.exec(summary);
  const cacheLine = /(\d+) of (\d+) gates cached/.exec(summary);
  const ran = /· ran (\d+(?:\.\d+)?)s/.exec(summary);
  const failedNames = failedList
    ? failedList[1].split(',').map((s) => s.trim()).filter(Boolean)
    : passedAll ? [] : gates.filter((g) => g.status === 'fail').map((g) => g.id);
  const total = cacheLine ? Number(cacheLine[2]) : passedAll ? Number(passedAll[1]) : gates.length;
  const skipped = gates.filter((g) => g.status === 'skip').length;
  const cachedN = cacheLine ? Number(cacheLine[1]) : gates.filter((g) => g.cached).length;
  const timed = gates.filter((g) => !g.cached && g.secs != null);
  const secs = ran ? Number(ran[1]) : timed.length ? timed.reduce((s, g) => s + g.secs, 0) : null;
  return {
    gates,
    total,
    failed: failedNames.length,
    skipped,
    passed: Math.max(0, total - failedNames.length - skipped),
    failedNames,
    secs,
    cacheHit: total ? Math.round((cachedN / total) * 100) : null,
    summary,
  };
}

/** `0.8s`, `42s`, `3m 05s`. */
function fmtSecs(s) {
  const n = Number(s);
  if (!Number.isFinite(n) || n < 0) return '';
  if (n < 10) return `${n.toFixed(1)}s`;
  if (n < 60) return `${Math.round(n)}s`;
  const m = Math.floor(n / 60);
  return `${m}m ${String(Math.round(n - m * 60)).padStart(2, '0')}s`;
}

/** The newest checks-pass / checks-fail event for repo#issue. */
function latestChecks(events = [], repo, issue) {
  let best = null;
  for (const ev of events) {
    if (ev.kind !== 'checks-pass' && ev.kind !== 'checks-fail') continue;
    if (ev.repo !== repo || Number(ev.issue) !== Number(issue)) continue;
    if (!best || Number(ev.seq) > Number(best.seq)) best = ev;
  }
  return best;
}

/**
 * Per-gate pills from a parsed tail, one per gate id: failed gates first, then timed, cached and skipped ones.
 * A failure the summary names but the tail cut still gets a pill.
 */
function gatePills(g) {
  // A retried gate appears once per attempt; its last line is the result.
  const gates = [...new Map((g?.gates || []).map((x) => [x.id, x])).values()];
  const seen = new Set(gates.map((x) => x.id));
  const failed = [
    ...gates.filter((x) => x.status === 'fail'),
    ...(g?.failedNames || []).filter((n) => !seen.has(n)).map((id) => ({ id, status: 'fail', cached: false, secs: null })),
  ].map((x) => ({ id: x.id, kind: 'fail', secs: x.secs }));
  const pass = gates.filter((x) => x.status === 'pass');
  return [
    ...failed,
    ...pass.filter((x) => !x.cached).map((x) => ({ id: x.id, kind: 'ok', secs: x.secs })),
    ...pass.filter((x) => x.cached).map((x) => ({ id: x.id, kind: 'cached', secs: x.secs })),
    ...gates.filter((x) => x.status === 'skip').map((x) => ({ id: x.id, kind: 'skip', secs: null })),
  ];
}

/** Compact row chip for a checks event: `33/33 ✓`, `✗ rust/clippy +1`, else plain `checks ✓` / `checks ✗`. */
function checksChip(ev) {
  if (!ev) return null;
  const pass = ev.kind === 'checks-pass';
  const g = parseGates(ev.data?.tail);
  if (!pass && g.failedNames.length) {
    const more = g.failedNames.length - 1;
    return { pass, text: `✗ ${g.failedNames[0]}${more ? ` +${more}` : ''}`, title: g.failedNames.join(', ') };
  }
  if (pass && g.total) return { pass, text: `${g.passed}/${g.total - g.skipped} ✓`, title: g.summary };
  return { pass, text: `checks ${pass ? '✓' : '✗'}`, title: '' };
}

const CI_EVENT = /^(ci|ci-.+|github-actions|actions|job-nightly)$/;

/**
 * GitHub Actions status / conclusion → chip tone. Only states that mean "still running" are pending; neutral,
 * skipped, a completed run with no conclusion and unknown values are neutral, so a failure never looks pending.
 */
function ciTone(v) {
  const s = String(v ?? '').toLowerCase();
  if (!s) return '';
  if (/^(success|pass(ed)?|ok|green|true)$/.test(s)) return 'pass';
  if (/^(fail(ed|ure)?|error|startup_failure|stale|cancel(l)?ed|timed?_?out|red|false|action_required)$/.test(s)) return 'fail';
  if (/^(queued|pending|waiting|requested|in_progress|running|expected)$/.test(s)) return 'pending';
  return 'neutral';
}

/**
 * CI / nightly status for an issue: the queue entry's `ci` (string or `{state|status|conclusion, url, name}`),
 * else the newest `ci*` / `github-actions` / `job-nightly` event for the issue. With `repoWide`, an issue with no
 * CI event of its own falls back to the repo's newest issue-less `job-nightly`. Null when drover reports none.
 */
function ciStatus(q, events = [], repo = q?.repo, issue = q?.issue, repoWide = false) {
  const own = q?.ci ?? q?.ci_status;
  if (own != null && own !== '') {
    const o = typeof own === 'object' ? own : { state: own };
    const tone = ciTone(o.conclusion ?? o.state ?? o.status);
    if (tone) return { tone, name: String(o.name || 'ci'), url: String(o.url || o.html_url || ''), state: String(o.conclusion ?? o.state ?? o.status) };
  }
  let best = null;
  let nightly = null;
  for (const ev of events) {
    if (!CI_EVENT.test(String(ev.kind || '')) || ev.repo !== repo) continue;
    const newer = (cur) => !cur || Number(ev.seq) > Number(cur.seq);
    if (ev.issue != null && Number(ev.issue) === Number(issue)) { if (newer(best)) best = ev; }
    else if (repoWide && ev.issue == null && ev.kind === 'job-nightly' && newer(nightly)) nightly = ev;
  }
  best = best || nightly;
  if (!best) return null;
  const d = best.data || {};
  const v = d.conclusion ?? d.state ?? d.status ?? d.ok ?? (d.error ? 'error' : '');
  const tone = ciTone(v);
  if (!tone) return null;
  const name = best.kind === 'job-nightly' ? 'nightly' : String(d.name || d.workflow || 'ci');
  return { tone, name, url: String(d.url || d.html_url || ''), state: String(v), ts: best.ts };
}

// The issue-sheet stage bar; `arch`, `design` and `verify` show only when configured or already used.
const WORKFLOW_STEPS = [
  { id: 'architect', label: 'arch', optional: true },
  { id: 'design', label: 'design', optional: true },
  { id: 'impl', label: 'impl' },
  { id: 'checking', label: 'checks' },
  { id: 'review', label: 'review' },
  { id: 'verify', label: 'verify', optional: true },
  { id: 'merged', label: 'merged' },
];
const PRE_IMPL = ['architect', 'design'];

/**
 * Stage bar for a queue entry: `[{id, label, status, note}]`, status one of done / active / fail / skip / todo.
 * `roles` are the repo's workflow roles when drover reports them; `checks` is the latest checks event's
 * result for the entry's head ('pass' / 'fail' / ''). A fix round marks the stage that sent it back red. A passed
 * arch / design stage shows as skipped only when `workflow.done` is reported and leaves it out.
 */
function workflowSteps(q, { roles = [], checks = '' } = {}) {
  const stage = String(q?.stage || 'queued');
  const wf = q?.workflow && typeof q.workflow === 'object' ? q.workflow : {};
  const reported = Array.isArray(wf.done);
  const done = new Set(reported ? wf.done.map(String) : []);
  const notes = wf.notes && typeof wf.notes === 'object' ? wf.notes : {};
  const verify = wf.verify && typeof wf.verify === 'object' ? wf.verify : null;
  const on = new Set((roles || []).map(String));
  const shown = WORKFLOW_STEPS.filter((s) => !s.optional || on.has(s.id) || done.has(s.id) || notes[s.id] || stage === s.id
    || (s.id === 'verify' && verify));
  const idx = (id) => shown.findIndex((s) => s.id === id);
  const hasPr = posInt(q?.pr_number) > 0;
  let active = -1;
  let fail = -1;
  if (stage === 'merged') active = shown.length;
  else if (stage === 'ready-to-merge') active = idx('merged');
  else if (stage === 'fix') {
    active = idx('impl');
    const verdictFail = String(q?.last_verdict || '').startsWith('FAIL');
    fail = checks === 'fail' ? idx('checking')
      : verify && verify.pass === false && idx('verify') >= 0 ? idx('verify')
      : verdictFail ? idx('review') : -1;
  } else if (stage === 'waiting-ask') {
    const pending = shown.find((s) => PRE_IMPL.includes(s.id) && !done.has(s.id));
    active = !hasPr && pending ? idx(pending.id) : idx(hasPr ? 'review' : 'impl');
  } else if (idx(stage) >= 0) active = idx(stage);
  return shown.map((s, i) => {
    let status = 'todo';
    if (i === fail) status = 'fail';
    else if (i === active) status = 'active';
    else if (i < active) status = reported && PRE_IMPL.includes(s.id) && !done.has(s.id) ? 'skip' : 'done';
    else if (PRE_IMPL.includes(s.id) && done.has(s.id)) status = 'done';
    return { id: s.id, label: s.label, status, note: PRE_IMPL.includes(s.id) ? String(notes[s.id] || '').trim() : '' };
  });
}

const ANVIL_UI_PORT = 3443;
const LOOPBACK = /^(localhost|127(\.\d+){3}|0\.0\.0\.0|\[?::1\]?)$/i;

/**
 * Build the web UI URL for an issue or PR (`issues` / `pulls`, with optional `sub: 'files'` for PR diffs).
 * For non-Anvil forges (GitHub, GitLab, Forgejo/Gitea, etc.), maps repo `web_url`s onto each forge's
 * native paths (`/pull/<n>[/files]`, `/-/merge_requests/<n>[/diffs]`, `/-/issues/<n>`, `/pulls/<n>[/files]`)
 * and passes through already-resolved item URLs without letting `base` (`drover.anvilUi`) override them.
 * For Anvil repos, maps API URLs (`:7781` / `/api/v1/repos/<repo>`) and loopback hosts onto `https://<host>:3443`
 * (or `base` when set), and preserves non-loopback repo `web_url`s (e.g. reverse-proxied Anvil UI) when `base`
 * is unset. Non-http(s) URLs return ''.
 */
function anvilUiUrl(kind, repo, n, { url = '', provider = '', slug = '', base = '', pageHost = '', sub = '' } = {}) {
  const num = posInt(n);
  if (!num || (kind !== 'issues' && kind !== 'pulls')) return '';
  const raw = String(url || '').trim();
  const isHttp = /^https?:\/\//i.test(raw);
  const b = String(base || '').trim().replace(/\/+$/, '');
  const hasBase = /^https?:\/\//i.test(b);
  const prov = String(provider || '').trim().toLowerCase();
  const host = /^https?:\/\/(\[[^\]]+\]|[^/:?#]+)/i.exec(raw)?.[1] || '';
  const isAnvilApi = /\/api\/v1\/repos\//.test(raw) || /:7781(?:\/|$)/.test(raw);
  const isAnvil = prov === 'anvil' || (!prov && (isAnvilApi || new RegExp(`:${ANVIL_UI_PORT}(?:\\/|$)`).test(raw)));
  const isGithub = !isAnvil && (prov === 'github' || (!prov && /(?:^|\.)github\.com$/i.test(host)));
  const isGitlab = !isAnvil && (prov === 'gitlab' || (!prov && (/(?:^|\.)gitlab\.com$|^gitlab\./i.test(host) || /\/merge_requests\/\d+(?:[/?#]|$)/i.test(raw))));
  const diffSuffix = kind === 'pulls' && sub === 'files' ? (isGitlab ? '/diffs' : '/files') : '';
  const sameKindRe = kind === 'pulls' ? /\/(?:pulls?|merge_requests)\/(\d+)(?:[/?#]|$)/i : /\/issues\/(\d+)(?:[/?#]|$)/i;
  const sameKindMatch = sameKindRe.exec(raw);
  const isSameItem = Boolean(sameKindMatch && Number(sameKindMatch[1]) === num);
  const stripItemTail = (u) => u.replace(/(?:\/-)?\/(?:issues|pulls?|merge_requests)\/\d+(?:\/.*)?$/i, '');

  if (!isAnvil) {
    if (!isHttp) return '';
    const clean = raw.split(/[?#]/)[0].replace(/\/+$/, '');
    if (isSameItem) {
      if (!diffSuffix) return raw;
      const m = /^(https?:\/\/.+?\/(?:pulls?|merge_requests)\/\d+)/i.exec(clean);
      return m ? m[1] + diffSuffix : '';
    }
    const repoBase = stripItemTail(clean);
    const seg = isGitlab
      ? (kind === 'pulls' ? '-/merge_requests' : '-/issues')
      : (isGithub && kind === 'pulls' ? 'pull' : kind);
    return `${repoBase}/${seg}/${num}${diffSuffix}`;
  }

  if (!hasBase && isHttp && !isAnvilApi && host && !LOOPBACK.test(host)) {
    const clean = raw.split(/[?#]/)[0].replace(/\/+$/, '');
    if (isSameItem) {
      if (!diffSuffix) return raw;
      const m = /^(https?:\/\/.+?\/pulls?\/\d+)/i.exec(clean);
      return m ? m[1] + diffSuffix : '';
    }
    return `${stripItemTail(clean)}/${kind}/${num}${diffSuffix}`;
  }

  const fromUrl = /\/api\/v1\/repos\/([^/?#]+)/.exec(raw) || new RegExp(`:${ANVIL_UI_PORT}/([^/?#]+)`).exec(raw);
  const name = (fromUrl ? decodeURIComponent(fromUrl[1]) : '') || String(slug || '').split('/').pop() || String(repo || '');
  if (!name) return '';
  const path = `/${encodeURIComponent(name)}/${kind}/${num}${diffSuffix}`;
  if (hasBase) return b + path;
  const h = host && !LOOPBACK.test(host) ? host : (String(pageHost || '').trim() || 'localhost');
  return `https://${h.includes(':') && !h.startsWith('[') ? `[${h}]` : h}:${ANVIL_UI_PORT}${path}`;
}

/** Map an event kind to its structured drawer layout category. */
function eventDrawerKind(kind) {
  const k = String(kind || '').trim().toLowerCase();
  if (k === 'merged' || k === 'pr-opened' || k === 'pr-edit') return 'pr';
  if (k === 'checks-pass') return 'checks-pass';
  if (k === 'checks-fail' || k === 'drive-error' || k === 'update-failed' || k === 'mirror-failed' || k === 'update-conflict' || /(?:^|-)(?:fail|failed|error)$/.test(k)) return 'error';
  if (k === 'ask-opened' || k === 'ask-answered' || k === 'needs-decision') return 'ask';
  if (k === 'lane-ended' || k === 'lane-stalled' || k === 'lane-spawned' || k === 'run-done' || k.startsWith('spawn-')) return 'lane';
  if (k === 'verdict' || k === 'review' || k.includes('verdict')) return 'verdict';
  return 'other';
}

/** Extract PASS / FAIL verdict tone and label from verdict or review-verdict event data. */
function extractVerdict(data = {}) {
  const d = data && typeof data === 'object' ? data : {};
  const direct = String(d.verdict ?? d.status ?? d.result ?? '').trim().toUpperCase();
  if (direct.startsWith('PASS')) return { label: 'PASS', tone: 'ok' };
  if (direct.startsWith('FAIL')) return { label: 'FAIL', tone: 'bad' };
  const body = String(d.body ?? '').trim();
  if (/^PASS\b/i.test(body)) return { label: 'PASS', tone: 'ok' };
  if (/^FAIL\b/i.test(body)) return { label: 'FAIL', tone: 'bad' };
  const joined = `${body}\n${String(d.tail ?? '')}\n${String(d.reason ?? '')}`;
  const matches = [...joined.matchAll(/\bVERDICT:\s*(PASS|FAIL)\b/gi)];
  if (matches.length) {
    const label = matches[matches.length - 1][1].toUpperCase();
    return { label, tone: label === 'PASS' ? 'ok' : 'bad' };
  }
  return { label: 'REVIEW', tone: 'neutral' };
}

/** True when `laneName` appears as an active lane in `lanes` or `status.active_lanes`. */
function isActiveLane(laneName, lanes = [], activeLanes = []) {
  const name = String(laneName || '').trim();
  if (!name) return false;
  const closed = new Set(['dead', 'done', 'exited', 'stopped', 'failed', 'errored', 'crashed', 'killed', 'completed', 'closed']);
  for (const list of [lanes, activeLanes]) {
    if (!Array.isArray(list)) continue;
    const hit = list.find((l) => String(l?.name ?? l?.lane ?? '').trim() === name);
    if (hit) {
      const exitRaw = hit.exit ?? hit.exit_code;
      if (exitRaw != null && exitRaw !== '' && Number.isFinite(Number(exitRaw))) return false;
      return !closed.has(String(hit.state || '').trim().toLowerCase());
    }
  }
  return false;
}

/**
 * Heavy-build slots from /api/v1/status: `heavy: {active, max, holders}` or flat `heavy_active` / `max_heavy` /
 * `heavy_slots`; with no active count, the in-flight lanes of repos marked `heavy`. `holders` are the
 * `{repo, issue, lane}` holding a slot: reported ones, else the active lanes (`lanes`, default the status's
 * `active_lanes`) of heavy repos. Null when drover reports none of it.
 */
function heavySlots(status, lanes = status?.active_lanes) {
  const h = status?.heavy && typeof status.heavy === 'object' ? status.heavy : {};
  const heavyRepos = (status?.repos || []).filter((r) => r.heavy === true);
  const heavyNames = new Set(heavyRepos.map((r) => r.name));
  let active = h.active ?? status?.heavy_active;
  const max = h.max ?? status?.max_heavy;
  const told = [h.holders, h.slots, status?.heavy_slots].find(Array.isArray);
  const holder = (x) => {
    const o = x && typeof x === 'object' ? x : { repo: x };
    const issue = Number(o.issue ?? o.number);
    return { repo: String(o.repo ?? '').trim(), issue: Number.isFinite(issue) && issue > 0 ? issue : null, lane: String(o.lane ?? o.name ?? '').trim() };
  };
  const holders = told ? told.map(holder).filter((x) => x.repo || x.lane)
    : [...new Map((Array.isArray(lanes) ? lanes : [])
      .filter((l) => heavyNames.has(l?.repo) && l.issue && !['dead', 'done', 'exited'].includes(l.state))
      .map((l) => [`${l.repo}#${l.issue}`, holder(l)])).values()];
  if (active == null && told) active = holders.length;
  if (active == null && heavyRepos.length) active = heavyRepos.reduce((s, r) => s + (Number(r.in_flight) || 0), 0);
  if (active == null && max == null) return null;
  const a = Number(active) || 0;
  const m = max == null || max === '' ? null : Number(max);
  return { active: a, max: Number.isFinite(m) ? m : null, full: Number.isFinite(m) && a >= m, repos: heavyRepos.map((r) => r.name), holders };
}

/** A usage percentage 0-100, else null. */
function pctOf(v) {
  if (typeof v === 'string' && !v.trim()) return null;
  const n = typeof v === 'string' ? Number(v.replace('%', '')) : v;
  return typeof n === 'number' && Number.isFinite(n) ? Math.max(0, Math.min(100, Math.round(n))) : null;
}

const PROVIDER_SHORT = {
  antigravity: 'agy',
  'antigravity-acp': 'agy',
  claude: 'claude',
  codex: 'codex',
  gemini: 'gemini',
};
const PROVIDER_TITLE = {
  antigravity: 'Antigravity',
  'antigravity-acp': 'Antigravity',
  claude: 'Claude',
  codex: 'Codex',
  gemini: 'Gemini',
};

function providerShort(p) {
  const k = String(p ?? '').trim().toLowerCase();
  return PROVIDER_SHORT[k] || k;
}

function providerTitle(p) {
  const k = String(p ?? '').trim().toLowerCase();
  return !k ? 'Other' : PROVIDER_TITLE[k] || (k[0].toUpperCase() + k.slice(1));
}

/** Terminal colour token for remaining quota %: sage >= 50, amber 15-49, red < 15. */
function quotaTone(leftPct) {
  if (leftPct == null || !Number.isFinite(leftPct)) return '';
  return leftPct >= 50 ? 'g' : leftPct >= 15 ? 'a' : 'r';
}

/** Epoch seconds from Unix s, Unix ms (>1e12), or ISO-8601 string, else null. */
function epochSecs(v) {
  if (v == null || v === '') return null;
  if (typeof v === 'number') {
    if (!Number.isFinite(v) || v <= 0) return null;
    return v > 1e12 ? Math.floor(v / 1000) : Math.floor(v);
  }
  const s = String(v).trim();
  if (!s) return null;
  if (/^\d+(?:\.\d+)?$/.test(s)) return epochSecs(Number(s));
  const ms = Date.parse(s);
  return Number.isFinite(ms) && ms > 0 ? Math.floor(ms / 1000) : null;
}

const DUR_UNIT = { s: 1, m: 60, h: 3600, d: 86400, w: 604800 };
const NAMED_DUR = { daily: 86400, weekly: 604800, monthly: 30 * 86400 };
function parseDurationSecs(v) {
  if (typeof v === 'number') return Number.isFinite(v) && v > 0 ? v : null;
  const s = String(v ?? '').trim();
  if (!s) return null;
  const low = s.toLowerCase();
  if (NAMED_DUR[low]) return NAMED_DUR[low];
  const m = /(?:^|[-_\s])(\d+(?:\.\d+)?)\s*([smhdw])(?:$|[-_\s])/i.exec(s);
  return m ? Number(m[1]) * DUR_UNIT[m[2].toLowerCase()] : null;
}

function windowDurationSecs(w) {
  if (!w || typeof w !== 'object') return null;
  const direct = w.duration_secs ?? w.window_secs ?? w.period_secs ?? w.duration_s;
  if (Number.isFinite(Number(direct)) && Number(direct) > 0) return Number(direct);
  if (Number.isFinite(Number(w.duration_ms)) && Number(w.duration_ms) > 0) return Number(w.duration_ms) / 1000;
  if (Number.isFinite(Number(w.duration_hours)) && Number(w.duration_hours) > 0) return Number(w.duration_hours) * 3600;
  if (Number.isFinite(Number(w.duration_mins)) && Number(w.duration_mins) > 0) return Number(w.duration_mins) * 60;
  if (Number.isFinite(Number(w.duration_days)) && Number(w.duration_days) > 0) return Number(w.duration_days) * 86400;
  return parseDurationSecs(w.duration) ?? parseDurationSecs(w.id ?? w.name ?? w.window ?? w.label);
}

/** Human countdown for a reset timestamp: `resets in 5d 4h`, `resets in 4h 28m`, `resets in 12m`, `resets soon`, else ''. */
function fmtResetIn(resetsAt, nowSec = Math.floor(Date.now() / 1000)) {
  const ts = epochSecs(resetsAt);
  if (ts == null) return '';
  const diff = ts - nowSec;
  if (diff <= 0) return diff > -3600 ? 'resets soon' : '';
  if (diff < 60) return 'resets in <1m';
  const mins = Math.floor(diff / 60);
  if (mins < 60) return `resets in ${mins}m`;
  const hrs = Math.floor(mins / 60);
  const remM = mins % 60;
  if (hrs < 24) return remM > 0 ? `resets in ${hrs}h ${remM}m` : `resets in ${hrs}h`;
  const days = Math.floor(hrs / 24);
  const remH = hrs % 24;
  return remH > 0 ? `resets in ${days}d ${remH}h` : `resets in ${days}d`;
}

/** Expected `% left` at linear burn pace (1-99), else null when reset/duration are absent or out of range. */
function paceLeftPct(w, nowSec = Math.floor(Date.now() / 1000)) {
  if (!w || w.resetsAt == null || !w.durationSecs || w.durationSecs <= 0) return null;
  const rem = w.resetsAt - nowSec;
  if (rem <= 0 || rem >= w.durationSecs) return null;
  return Math.max(1, Math.min(99, Math.round((rem / w.durationSecs) * 100)));
}

function windowOrderRank(id) {
  const low = String(id || '').trim().toLowerCase();
  if (low === '5h') return 0;
  if (low === '7d') return 1;
  return 2;
}

function sortWindows(wins) {
  if (wins.length < 2) return wins;
  return [...wins].sort((a, b) => windowOrderRank(a.id) - windowOrderRank(b.id));
}

function normalizeWindow(w) {
  if (!w || typeof w !== 'object') return null;
  const id = String(w.id ?? w.name ?? w.window ?? w.label ?? '').trim();
  const rawLeft = pctOf(w.left_pct ?? w.leftPct ?? w.remaining_pct ?? w.remainingPct);
  const usedPct = pctOf(w.used_pct ?? w.usedPct ?? (rawLeft != null ? 100 - rawLeft : null));
  const leftPct = usedPct != null ? 100 - usedPct : null;
  const resetsAt = epochSecs(w.resets_at ?? w.resetsAt ?? w.reset_at ?? w.resetAt);
  const durationSecs = windowDurationSecs(w);
  if (!id && usedPct == null && resetsAt == null) return null;
  return { id, usedPct, leftPct, resetsAt, durationSecs };
}

function normalizeAccount(a, group = null) {
  const o = a && typeof a === 'object' ? a : { name: a };
  const rawBase = String(o.name ?? o.id ?? '').trim();
  let provider = String(group?.provider ?? o.provider ?? o.agent ?? '').trim();
  let account = rawBase;
  if (!provider && rawBase.includes('/')) {
    const i = rawBase.indexOf('/');
    provider = rawBase.slice(0, i);
    account = rawBase.slice(i + 1);
  }
  const name = rawBase && provider && !rawBase.includes('/') ? `${provider}/${rawBase}` : rawBase;
  if (!name) return null;
  const flow = o.flow && typeof o.flow === 'object' ? o.flow.state : o.flow;
  const state = String(o.state ?? o.status ?? flow ?? '').trim();
  const signedOut = o.signed_in === false || /signed.?out|logged.?out/i.test(state);
  const ending = o.ending === true;
  const rateLimited = o.rate_limited === true || /limit|throttl|exhaust/i.test(state);
  const rawWins = Array.isArray(o.windows) && o.windows.length
    ? o.windows
    : Array.isArray(o.usage?.windows) ? o.usage.windows : [];
  const windows = sortWindows(rawWins.map(normalizeWindow).filter(Boolean));
  const w7 = windows.find((w) => w.id.toLowerCase() === '7d');
  const winUsed = windows.map((w) => w.usedPct).filter((v) => v != null);
  const maxWinUsed = winUsed.length ? Math.max(...winUsed) : null;
  const explicitMax = pctOf(o.max_used_pct ?? o.usage?.max_used_pct);
  const rawLeft = pctOf(o.left_pct ?? o.leftPct ?? o.remaining_pct ?? o.usage?.left_pct);
  const used7d = pctOf(w7?.usedPct ?? o.used_7d ?? o.usage_7d ?? explicitMax ?? o.used_pct ?? o.usage?.used_pct);
  const usedPct = maxWinUsed != null && explicitMax != null
    ? Math.max(explicitMax, maxWinUsed)
    : pctOf(maxWinUsed ?? explicitMax ?? o.used_pct ?? o.usage?.used_pct ?? o.used_7d ?? o.usage_7d ?? (rawLeft != null ? 100 - rawLeft : null));
  const leftPct = usedPct != null ? 100 - usedPct : null;
  const resetsAt = epochSecs(o.resets_at ?? o.resetsAt ?? o.reset_at ?? o.usage?.resets_at ?? o.usage?.resetsAt);
  const groupActive = group?.active != null && String(group.active).trim() !== '' && account === String(group.active).trim();
  const active = groupActive || o.active === true || o.current === true
    || (group == null && o.active == null && o.current == null && o.preferred === true);
  const runsVal = o.runs ?? o.lanes ?? o.active_lanes;
  const runs = runsVal != null && runsVal !== '' && Number.isFinite(Number(runsVal)) ? Number(runsVal) : null;
  const tone = signedOut || /error|fail|expired|invalid|down|revoked/i.test(state) ? 'bad'
    : rateLimited || ending || /cool|wait|paused/i.test(state) ? 'warn'
    : state ? 'ok' : '';
  return {
    name, account: account || name, provider, state, tone,
    lanes: o.lanes ?? o.active_lanes ?? null, runs, ending, windows, resetsAt,
    used7d, usedPct, leftPct, active, rateLimited, signedOut,
  };
}

function isProviderGroup(entry) {
  return Boolean(entry && typeof entry === 'object' && Array.isArray(entry.accounts));
}

/** Lead signed-in account for a provider: active one, else highest headroom (% left), else most runs. */
function pickProviderLead(signedIn) {
  if (!signedIn.length) return null;
  return signedIn.find((a) => a.active) || [...signedIn].sort((a, b) =>
    ((b.leftPct ?? -1) - (a.leftPct ?? -1)) || ((b.runs ?? 0) - (a.runs ?? 0))
  )[0];
}

/**
 * Provider-grouped Shed accounts from /api/v1/status (`accounts` or `shed_accounts`).
 * Unwraps nested provider groups (`[{ provider, active, rotation, accounts: [...] }]`) while staying
 * backwards-compatible with legacy flat arrays (`[{ provider, name, ... }]` or bare names).
 */
function shedAccountGroups(status) {
  const raw = Array.isArray(status?.accounts) ? status.accounts
    : Array.isArray(status?.shed_accounts) ? status.shed_accounts : [];
  const groups = [];
  const flatByProv = new Map();
  const ensureFlat = (prov) => {
    const key = prov || '';
    if (!flatByProv.has(key)) {
      const g = { provider: key, short: providerShort(key), title: providerTitle(key), active: '', rotation: [], accounts: [] };
      flatByProv.set(key, g);
      groups.push(g);
    }
    return flatByProv.get(key);
  };
  for (const entry of raw) {
    if (isProviderGroup(entry)) {
      const prov = String(entry.provider ?? '').trim();
      const active = String(entry.active ?? '').trim();
      const rotation = Array.isArray(entry.rotation) ? entry.rotation.map(String) : [];
      const accounts = entry.accounts.map((a) => normalizeAccount(a, { provider: prov, active })).filter(Boolean);
      groups.push({ provider: prov, short: providerShort(prov), title: providerTitle(prov), active, rotation, accounts });
    } else {
      const acct = normalizeAccount(entry, null);
      if (!acct) continue;
      const g = ensureFlat(acct.provider);
      if (acct.active && !g.active) g.active = acct.account;
      g.accounts.push(acct);
    }
  }
  return groups.map((g) => {
    const signedIn = g.accounts.filter((a) => !a.signedOut).sort((a, b) =>
      (a.active !== b.active ? (a.active ? -1 : 1) : 0)
      || ((b.leftPct ?? -1) - (a.leftPct ?? -1))
      || a.account.localeCompare(b.account)
    );
    const signedOut = g.accounts.filter((a) => a.signedOut);
    return { ...g, signedIn, signedOut, lead: pickProviderLead(signedIn) };
  });
}

/** Flat list of Shed accounts from /api/v1/status (unwrapped from nested provider groups or flat arrays). */
function shedAccounts(status) {
  return shedAccountGroups(status).flatMap((g) => g.accounts);
}

/**
 * Host and backup health from /api/v1/status: `host` (a name, or `{name, ...facts}`) and `backup` (a state, or
 * `{state|status|ok, last_at|at, error}`, at the top level or under `host`). Null when neither is reported.
 */
const BACKUP_BAD = /\b(?:fail\w*|err\w*|stale|down|off(?:line)?|missing|broken|unhealthy|degraded|not)\b/i;
const BACKUP_OK = /\b(?:ok|fresh|stream\w*|healthy|up)\b/i;
function hostHealth(status) {
  const h = status?.host;
  const hostObj = h && typeof h === 'object' ? h : {};
  const name = String(typeof h === 'string' ? h : hostObj.name ?? hostObj.hostname ?? '').trim();
  const facts = Object.entries(hostObj)
    .filter(([k, v]) => !['name', 'hostname', 'backup'].includes(k) && (typeof v === 'string' || typeof v === 'number' || typeof v === 'boolean'))
    .map(([k, v]) => [k.replace(/_/g, ' '), String(v)]);
  const b = status?.backup ?? hostObj.backup;
  let backup = null;
  if (b != null && b !== '') {
    const o = typeof b === 'object' ? b : { state: b };
    const state = String(o.state ?? o.status ?? (o.ok === true ? 'ok' : o.ok === false ? 'failing' : '')).trim();
    const at = Number(o.last_at ?? o.last_sync ?? o.at ?? o.ts) || null;
    const error = String(o.error ?? '').trim();
    // Whole words only: `unhealthy` or `broken` must not read as `healthy` / `ok`; bad words win over good ones.
    const tone = error || BACKUP_BAD.test(state) ? 'bad' : BACKUP_OK.test(state) ? 'ok' : '';
    backup = { state, at, error, tone };
  }
  if (!name && !facts.length && !backup) return null;
  return { name, facts, backup };
}

/** The slug of an issue's first `epic:<slug>` label, else '' (visual grouping only). */
function epicOf(labels = []) {
  for (const l of labels || []) {
    const m = /^epic:\s*(\S.*)$/i.exec(String(l ?? '').trim());
    if (m) return m[1].trim();
  }
  return '';
}

/** Rows in their order; one epic's members gather at its first member's place, the rest stay single. */
function epicSegments(rows = []) {
  const out = [];
  const at = new Map();
  for (const it of rows) {
    const slug = epicOf(it.labels);
    if (!slug) { out.push({ epic: '', rows: [it] }); continue; }
    if (!at.has(slug)) { at.set(slug, out.length); out.push({ epic: slug, rows: [] }); }
    out[at.get(slug)].rows.push(it);
  }
  return out;
}

/** Epic slug → { merged, total } over every known issue (open and closed, first copy wins). */
function epicProgress(issues = [], queue = []) {
  const mergedQ = new Set(queue.filter((q) => q.stage === 'merged').map((q) => queueKey(q.repo, q.issue)));
  const seen = new Set();
  const out = new Map();
  for (const it of issues) {
    const slug = epicOf(it.labels);
    if (!slug) continue;
    const k = queueKey(it.repo, it.number);
    if (seen.has(k)) continue;
    seen.add(k);
    const p = out.get(slug) || { merged: 0, total: 0 };
    p.total++;
    if (String(it.state || '').toLowerCase() === 'closed' || mergedQ.has(k)) p.merged++;
    out.set(slug, p);
  }
  return out;
}
/**
 * One clean blocker list per row: `blocked_by` plus any `#N` in a `blocked by …` waiting note (drover reports the
 * same blockers both ways), deduped and sorted. A blocked-by note is then dropped; any other note is kept.
 */
function blockedInfo(waiting, blockedBy = [], self = null) {
  const w = String(waiting ?? '').trim();
  const fromWait = /^blocked\b/i.test(w);
  const noted = fromWait ? (w.match(/#\d+/g) || []).join(' ') : '';
  return { blocked: parseBlockers(`${(blockedBy || []).join(' ')} ${noted}`, self), waiting: fromWait ? '' : w };
}

/** `blocked by #3, #5`, or '' with no blockers. */
function blockedText(nums = []) {
  return nums.length ? `blocked by ${nums.map((n) => `#${n}`).join(', ')}` : '';
}

/** `blocked by` then one non-breaking `#N` chip per blocker, so a wrapped list never tears a pill border. */
function blockedHtml(nums = []) {
  const ns = nums.map(Number).filter((n) => Number.isInteger(n) && n > 0);
  if (!ns.length) return '';
  const chips = ns.map((n) => `<span class="lbl paused">#${n}</span>`).join('');
  return `<span class="blk" data-blocked title="${blockedText(ns)}"><span class="blk-k">blocked by</span>${chips}</span>`;
}

/**
 * Dependency rail layout over rows in display order (`{repo, number, blocked}`). Each blocker shown gets one
 * track spanning it and its shown dependents (same repo). Tracks are reused greedily: a span takes the first
 * track whose last span ended at or above its first row, so a chain (#1 → #2 → #3) runs down one column.
 * → `{edges: [{from, to, track}], tracks, nodes}` with row indices.
 */
function dagLayout(rows = []) {
  const at = new Map();
  rows.forEach((r, i) => { const k = queueKey(r.repo, r.number); if (!at.has(k)) at.set(k, i); });
  const deps = new Map();
  rows.forEach((r, i) => {
    if (at.get(queueKey(r.repo, r.number)) !== i) return;
    for (const n of r.blocked || []) {
      const b = at.get(queueKey(r.repo, n));
      if (b == null || b === i) continue;
      if (!deps.has(b)) deps.set(b, new Set());
      deps.get(b).add(i);
    }
  });
  const spans = [...deps].map(([b, set]) => {
    const d = [...set].sort((x, y) => x - y);
    return { b, d, lo: Math.min(b, d[0]), hi: Math.max(b, d[d.length - 1]) };
  }).sort((x, y) => (x.lo - y.lo) || (x.hi - y.hi) || (x.b - y.b));
  const ends = [];
  const edges = [];
  for (const s of spans) {
    let t = ends.findIndex((hi) => hi <= s.lo);
    if (t < 0) t = ends.length;
    ends[t] = s.hi;
    for (const to of s.d) edges.push({ from: s.b, to, track: t });
  }
  const nodes = [...new Set(edges.flatMap((e) => [e.from, e.to]))].sort((a, b) => a - b);
  return { edges, tracks: ends.length, nodes };
}

/** Row i's direct blockers (`up`) and dependents (`down`) in a dagLayout. */
function dagNeighbors(layout, i) {
  const edges = layout?.edges || [];
  return { up: edges.filter((e) => e.to === i).map((e) => e.from), down: edges.filter((e) => e.from === i).map((e) => e.to) };
}

/** The rail shows when there are edges and it is switched on, or left on auto with one repo filtered. */
function dagShown(mode, repoFilter, layout) {
  if (!layout?.edges?.length) return false;
  return mode === '1' || (mode !== '0' && Boolean(repoFilter));
}

/** Rail geometry: wide hosts keep the roomy pitch; narrow ones (< DAG_NARROW px) tighten it and cap the columns. */
const DAG = { x0: 6.5, gap: 10, r: 5, pad: 6, dot: 3, max: 12 };
const DAG_NARROW = 560;
const DAG_TIGHT = { ...DAG, x0: 5.5, gap: 9, r: 4, pad: 4, dot: 2.5, max: 5 };
/** Muted chain colours, one per rail column (see `.dag .tN` in index.html). */
const DAG_HUES = 4;

/** Geometry for a host this wide. */
function dagGeom(width) {
  return Number.isFinite(width) && width > 0 && width < DAG_NARROW ? DAG_TIGHT : DAG;
}

/** Columns actually drawn: overflow folds into the last one. */
const dagCols = (tracks, g = DAG) => Math.min(tracks, g.max);

function dagWidth(tracks, g = DAG) {
  return tracks ? Math.ceil(g.x0 + dagCols(tracks, g) * g.gap + g.pad) : 0;
}

const dagNum = (n) => String(Math.round(n * 10) / 10);

/** One edge: out of the blocker's node, along its track, into the dependent's node, with rounded elbows. */
function dagPath(e, ya, yb, g = DAG) {
  const x0 = g.x0;
  const xt = x0 + (Math.min(e.track, g.max - 1) + 1) * g.gap;
  const s = yb >= ya ? 1 : -1;
  const r = Math.min(g.r, Math.abs(yb - ya) / 2);
  const f = dagNum;
  return `M${f(x0)} ${f(ya)}H${f(xt - r)}Q${f(xt)} ${f(ya)} ${f(xt)} ${f(ya + s * r)}V${f(yb - s * r)}Q${f(xt)} ${f(yb)} ${f(xt - r)} ${f(yb)}H${f(x0)}`;
}

/**
 * The rail SVG for a layout, given each row's centre y; blocked rows get hollow nodes. Each column gets a muted
 * chain colour (`tN`); edges past the column cap fold into the last column, dashed (`ov`).
 */
function dagSvg(layout, ys = [], height = 0, g = DAG) {
  if (!layout?.edges?.length) return '';
  const w = dagWidth(layout.tracks, g);
  const blocked = new Set(layout.edges.map((e) => e.to));
  const paths = layout.edges
    .filter((e) => Number.isFinite(ys[e.from]) && Number.isFinite(ys[e.to]))
    .map((e) => {
      const col = Math.min(e.track, g.max - 1);
      const cls = `t${col % DAG_HUES}${e.track >= g.max ? ' ov' : ''}`;
      return `<path d="${dagPath(e, ys[e.from], ys[e.to], g)}" class="${cls}" data-dag-from="${e.from}" data-dag-to="${e.to}"></path>`;
    }).join('');
  const dots = layout.nodes
    .filter((i) => Number.isFinite(ys[i]))
    .map((i) => `<circle cx="${dagNum(g.x0)}" cy="${dagNum(ys[i])}" r="${g.dot}" data-dag-node="${i}"${blocked.has(i) ? ' class="bk"' : ''}></circle>`).join('');
  return `<svg class="dag" width="${w}" height="${Math.ceil(height)}" viewBox="0 0 ${w} ${Math.ceil(height)}" aria-hidden="true">${paths}${dots}</svg>`;
}

// Logbook paging. The board's live window is the newest BOARD_EVENTS events; the logbook extends it downwards a page
// at a time with `before_seq`, asking drover for just the tab's kinds. Drover versions that ignore either param are
// detected from the page itself and handled client-side (filtering in renderEvents, a growing `limit` for paging).
const BOARD_EVENTS = 250;
const EVENT_PAGE = 100;
const EVENT_LIMIT_MAX = 500;
/** Server-side `kind=` list per logbook tab; null tabs (all, lanes: open-ended kind names) filter only client-side. */
const EVENT_KINDS = {
  merges: ['merged'],
  verdicts: ['verdict'],
  asks: ['ask-opened', 'ask-answered', 'needs-decision'],
  important: ['merged', 'verdict', 'ask-opened', 'ask-answered', 'needs-decision'],
};

/** `GET /api/v1/events` URL for one logbook page. */
function eventsUrl({ repo = '', kinds = null, before = null, limit = EVENT_PAGE } = {}) {
  const q = [];
  if (repo) q.push(`repo=${encodeURIComponent(repo)}`);
  if (kinds?.length) q.push(`kind=${kinds.map(encodeURIComponent).join(',')}`);
  if (before != null) q.push(`before_seq=${before}`);
  q.push(`limit=${limit}`);
  return `/api/v1/events?${q.join('&')}`;
}

/** Lowest seq loaded, or null for none. */
function oldestSeq(events = []) {
  let m = null;
  for (const ev of events) {
    const s = Number(ev.seq);
    if (Number.isFinite(s) && (m == null || s < m)) m = s;
  }
  return m;
}

/** What a page shows the server honoured: `before` false when it holds a seq at/after before_seq, `kind` likewise. */
function pageHonours(page = [], { before = null, kinds = null } = {}) {
  return {
    before: before == null || page.every((ev) => Number(ev.seq) < before),
    kind: !kinds?.length || page.every((ev) => kinds.includes(String(ev.kind || ''))),
  };
}

/** Union of two event lists by seq (later copies win), newest first. */
function mergeEvents(a = [], b = []) {
  const by = new Map();
  for (const ev of [...a, ...b]) by.set(Number(ev.seq), ev);
  return [...by.values()].sort((x, y) => (Number(y.ts) || 0) - (Number(x.ts) || 0) || Number(y.seq) - Number(x.seq));
}

/**
 * Fold a fresh live window into the logbook without dropping scrolled-back history. The log stays gap-free: when
 * the window is full and starts above everything loaded, the events in between are unknown, so the log restarts.
 */
function foldLive(log = [], fresh = [], windowSize = BOARD_EVENTS) {
  if (!log.length) return fresh.slice();
  const newest = log.reduce((m, ev) => Math.max(m, Number(ev.seq) || 0), 0);
  const gap = fresh.length >= windowSize && (oldestSeq(fresh) ?? 0) > newest + 1;
  return gap ? fresh.slice() : mergeEvents(log, fresh);
}

// ---- [jobs] tab (#58): fleet ops, schedule/ratchet formatting, status reconciliation, metric trends ----
const FLEET_OPS = [
  { id: 'housekeep', label: 'housekeep', path: '/api/v1/ops/housekeep', body: false },
  { id: 'mirror', label: 'mirror', path: '/api/v1/ops/mirror-sync', body: true },
  { id: 'watch', label: 'watch', path: '/api/v1/ops/mirror-watch', body: true },
  { id: 'run-due', label: 'run due', path: '/api/v1/ops/jobs-run', body: true },
];
const JOB_DORMANT_LANE_STATES = new Set(['idle', 'asleep']);
const JOB_RUN_HOLD_MS = 15_000;

function laneNameOf(lane) {
  return String(lane?.name ?? lane?.lane ?? '').trim();
}

function isJobLaneLive(lane) {
  if (!lane || typeof lane !== 'object') return false;
  const exitRaw = lane.exit ?? lane.exit_code;
  if (exitRaw != null && exitRaw !== '' && Number.isFinite(Number(exitRaw))) return false;
  const st = String(lane.state || '').trim().toLowerCase();
  return LIVE_CONTROL_STATES.has(st) && !JOB_DORMANT_LANE_STATES.has(st);
}

function laneTimestamp(lane) {
  let best = 0;
  for (const v of [lane?.ended_at, lane?.finished_at, lane?.updated_at, lane?.since, lane?.started_at, lane?.created_at]) {
    const ts = epochSecs(v);
    if (ts != null && ts > best) best = ts;
  }
  return best;
}

function matchingJobLanes(job, lanes) {
  if (!Array.isArray(lanes)) return [];
  const expectedLane = `drv-${job?.repo || ''}-job-${job?.job || ''}`;
  const jobLaneName = String(job?.active_lane || '').trim();
  return lanes.filter((l) => {
    const n = laneNameOf(l);
    return Boolean(n) && (n === jobLaneName || n === expectedLane);
  });
}

function pickJobLane(candidates, preferredName = '') {
  if (!candidates.length) return null;
  const named = preferredName ? candidates.filter((l) => laneNameOf(l) === preferredName) : [];
  const pool = named.length ? named : candidates;
  let best = pool[0];
  let bestTs = laneTimestamp(best);
  for (let i = 1; i < pool.length; i++) {
    const ts = laneTimestamp(pool[i]);
    if (ts > bestTs) {
      best = pool[i];
      bestTs = ts;
    }
  }
  return best;
}

function hasLiveJobLane(job, lanes = null) {
  return matchingJobLanes(job, lanes).some(isJobLaneLive);
}

function savedJobStatus(raw) {
  if (raw === 'ok' || raw === 'pass' || raw === 'success') return 'ok';
  if (raw === 'error' || raw === 'err' || raw === 'fail' || raw === 'failed') return 'error';
  if (raw === 'skipped' || raw === 'skip') return 'skipped';
  return '';
}

function deadJobLaneStatus(lane) {
  const exitRaw = lane.exit ?? lane.exit_code;
  const hasExit = exitRaw != null && exitRaw !== '' && Number.isFinite(Number(exitRaw));
  const st = String(lane.state || '').trim().toLowerCase();
  const failedState = /fail|dead|error|crash|kill/i.test(st);
  if (failedState) return 'error';
  if (hasExit) return Number(exitRaw) === 0 ? 'ok' : 'error';
  if (st === 'done' || st === 'completed') return 'ok';
  if (JOB_DORMANT_LANE_STATES.has(st)) return null;
  return 'error';
}

/** Unwrap GET /api/v1/jobs whether the server returns a bare array or `{ jobs: [...] }`. */
function normalizeJobsPayload(data) {
  if (Array.isArray(data)) return data;
  if (data && Array.isArray(data.jobs)) return data.jobs;
  return [];
}

/** Compact schedule cadence label (`24h`, `7d`, `12h`, `30m`, `1h30m`, `1d12h`). */
function fmtCadence(intervalSecs) {
  const s = Number(intervalSecs);
  if (!Number.isFinite(s) || s <= 0) return '';
  const sec = Math.round(s);
  if (sec < 60) return `${sec}s`;
  if (sec < 3600) {
    const m = Math.floor(sec / 60);
    const remS = sec % 60;
    return remS ? `${m}m${remS}s` : `${m}m`;
  }
  if (sec <= 86400) {
    const h = Math.floor(sec / 3600);
    const remM = Math.floor((sec % 3600) / 60);
    return remM ? `${h}h${remM}m` : `${h}h`;
  }
  const d = Math.floor(sec / 86400);
  const remH = Math.floor((sec % 86400) / 3600);
  return remH ? `${d}d${remH}h` : `${d}d`;
}

/** Compact duration for last/next run (`45s`, `12m`, `4h`, `20h`, `3d`). */
function fmtCompactDur(secs) {
  const d = Math.max(0, Math.floor(Number(secs) || 0));
  if (d < 60) return `${d}s`;
  if (d < 3600) return `${Math.floor(d / 60)}m`;
  if (d < 86400) return `${Math.floor(d / 3600)}h`;
  return `${Math.floor(d / 86400)}d`;
}

/** `{ lastText, nextText, due }` for a scheduled/ratchet job row. */
function jobTiming(job, nowSec = Math.floor(Date.now() / 1000), isRunning = null) {
  const hasLast = job?.last_run_at != null && Number(job.last_run_at) > 0;
  const lastText = hasLast ? `last ${fmtCompactDur(Math.max(0, nowSec - Number(job.last_run_at)))}` : 'never run';
  const running = isRunning === true
    || (isRunning == null && (String(job?.status || '').toLowerCase() === 'running' || Boolean(job?.active_lane)));
  if (running) {
    return { lastText, nextText: 'running now', due: false };
  }
  if (job?.enabled === false) return { lastText, nextText: 'disabled', due: false };
  if (job?.repo_paused) return { lastText, nextText: 'paused', due: false };
  if (job?.due === true) return { lastText, nextText: 'due now', due: true };
  if (job?.next_run_at != null && Number(job.next_run_at) > 0) {
    const rem = Number(job.next_run_at) - nowSec;
    return rem <= 0
      ? { lastText, nextText: 'due now', due: true }
      : { lastText, nextText: `next ${fmtCompactDur(rem)}`, due: false };
  }
  const hasInterval = Number(job?.interval_secs) > 0;
  if (hasLast && hasInterval) {
    const rem = Number(job.last_run_at) + Number(job.interval_secs) - nowSec;
    return rem <= 0
      ? { lastText, nextText: 'due now', due: true }
      : { lastText, nextText: `next ${fmtCompactDur(rem)}`, due: false };
  }
  if (hasInterval) {
    return job?.due === false
      ? { lastText, nextText: 'scheduled', due: false }
      : { lastText, nextText: 'due now', due: true };
  }
  return { lastText, nextText: 'manual', due: false };
}

/** Reconcile a job's live status against active lanes and optimistic in-flight runs. */
function effectiveJobStatus(job, lanes = null, runningKeys = null) {
  const key = `${job?.repo || ''}/${job?.job || ''}`;
  const jobLaneName = String(job?.active_lane || '').trim();
  const hasLanes = Array.isArray(lanes);
  const matchingLanes = hasLanes ? matchingJobLanes(job, lanes) : [];
  const liveLane = pickJobLane(matchingLanes.filter(isJobLaneLive), jobLaneName);
  const deadLane = !liveLane ? pickJobLane(matchingLanes, jobLaneName) : null;
  const namedDeadLane = Boolean(deadLane && jobLaneName && laneNameOf(deadLane) === jobLaneName);
  const optimistic = Boolean(runningKeys?.has(key));
  const activeLane = liveLane
    ? laneNameOf(liveLane)
    : (!hasLanes ? jobLaneName : '');
  const raw = String(job?.status || '').trim().toLowerCase();
  const isRunning = optimistic || Boolean(liveLane) || (!hasLanes && (raw === 'running' || Boolean(jobLaneName)));
  const saved = savedJobStatus(raw);

  let status = 'never';
  if (isRunning) {
    status = 'running';
  } else if (namedDeadLane) {
    const laneRes = deadJobLaneStatus(deadLane);
    status = laneRes ?? (saved || 'ok');
  } else if (saved) {
    status = saved;
  } else if (deadLane) {
    status = deadJobLaneStatus(deadLane) ?? 'ok';
  } else if (hasLanes && raw === 'running') {
    status = 'error';
  }
  return { status, activeLane, isRunning };
}

/** Tiny tone tag (`ratchet` / `built-in` / custom kind) beside the job name. */
function jobToneTag(job) {
  if (job?.ratchet || job?.kind === 'ratchet') return { text: 'ratchet', cls: 'jtag-ratchet' };
  if (job?.builtin || job?.kind === 'builtin') return { text: 'built-in', cls: 'jtag-builtin' };
  const kind = String(job?.kind || '').trim();
  if (kind && kind !== 'agent' && kind !== 'scheduled') return { text: kind, cls: 'jtag-kind' };
  return null;
}

/** Format a ratchet metric value + unit (`14ms`, `1.5s`, `92%`, `420 lines`). */
function fmtMetricValue(value, unit = '') {
  if (value == null || value === '') return '';
  const n = Number(value);
  const numStr = Number.isFinite(n)
    ? (Number.isInteger(n) ? String(n) : String(Number(n.toFixed(2))))
    : String(value);
  const u = String(unit || '').trim();
  if (!u) return numStr;
  const tight = /^(%|ms|s|us|ns|b|kb|mb|gb|kib|mib)$/i.test(u);
  return tight ? `${numStr}${u}` : `${numStr} ${u}`;
}

/**
 * Trend summary for a held ratchet metric `{ name, value, prev_value, unit, better, slipped }`:
 * sage (`g`) when improved (`status-ms 14ms ↓`), terracotta (`r`) when regressed (`status-ms 28ms slipped ↑`),
 * muted (`m`) when unchanged or first sample.
 */
function metricTrend(m) {
  const name = String(m?.name || 'metric');
  const val = Number(m?.value);
  const hasPrev = m?.prev_value != null && m.prev_value !== '' && Number.isFinite(Number(m.prev_value));
  const prev = hasPrev ? Number(m.prev_value) : null;
  const higherBetter = /^(high|up|more|max|gt)/i.test(String(m?.better || ''));
  const valText = fmtMetricValue(m?.value, m?.unit);
  const prevText = hasPrev ? fmtMetricValue(m.prev_value, m?.unit) : '';
  let arrow = '';
  let state = 'steady';
  if (hasPrev && Number.isFinite(val) && val !== prev) {
    arrow = val < prev ? '↓' : '↑';
    const improved = higherBetter ? val > prev : val < prev;
    state = m?.slipped === true ? 'slipped' : (improved ? 'improved' : 'slipped');
  } else if (m?.slipped === true) {
    state = 'slipped';
    arrow = higherBetter ? '↓' : '↑';
  }
  const tone = state === 'improved' ? 'g' : state === 'slipped' ? 'r' : 'm';
  const label = state === 'slipped'
    ? `${name} ${valText} slipped${arrow ? ` ${arrow}` : ''}`.trim()
    : `${name} ${valText}${arrow ? ` ${arrow}` : ''}`.trim();
  return { name, valText, prevText, arrow, state, tone, label };
}

/** Extract `{ number, title, url }` from a job's `open_issue` field (number or object), or null. */
function jobOpenIssue(job) {
  const oi = job?.open_issue;
  if (oi == null || oi === '' || oi === 0) return null;
  if (typeof oi === 'object') {
    const n = Number(oi.number ?? oi.issue);
    if (!Number.isInteger(n) || n <= 0) return null;
    return { number: n, title: String(oi.title || ''), url: String(oi.url || '') };
  }
  const n = Number(oi);
  if (!Number.isInteger(n) || n <= 0) return null;
  return { number: n, title: '', url: '' };
}

/**
 * Group jobs by repo in deterministic order (status repos first, then extra repos sorted alphabetically),
 * splitting active repos from paused/disabled repos for the `[paused repos (N) ▸]` disclosure.
 */
function groupJobsByRepo(jobs = [], statusRepos = [], lanes = null, runningKeys = null, nowSec = Math.floor(Date.now() / 1000)) {
  const statusByName = new Map((statusRepos || []).map((r) => [r.name, r]));
  const byRepo = new Map();
  for (const j of jobs || []) {
    const repo = String(j?.repo || '');
    if (!repo) continue;
    if (!byRepo.has(repo)) byRepo.set(repo, []);
    byRepo.get(repo).push(j);
  }
  const order = [];
  for (const r of statusRepos || []) {
    if (byRepo.has(r.name)) order.push(r.name);
  }
  for (const name of [...byRepo.keys()].sort()) {
    if (!order.includes(name)) order.push(name);
  }
  const active = [];
  const paused = [];
  for (const repo of order) {
    const list = byRepo.get(repo) || [];
    const sr = statusByName.get(repo);
    const isPaused = Boolean(sr?.paused) ||
      (list.length > 0 && list.every((j) => j.repo_paused === true)) ||
      (list.length > 0 && list.every((j) => j.enabled === false));
    let running = 0;
    let due = 0;
    for (const j of list) {
      const eff = effectiveJobStatus(j, lanes, runningKeys);
      if (eff.isRunning) running++;
      else if (jobTiming(j, nowSec, false).due) due++;
    }
    const group = { repo, paused: isPaused, jobs: list, running, due };
    (isPaused ? paused : active).push(group);
  }
  return { active, paused };
}

/** Concise toast summary from a `/api/v1/ops/*` response payload. */
function opsSummary(label, res) {
  if (!res || typeof res !== 'object') return `${label}: done`;
  if (typeof res.summary === 'string' && res.summary.trim()) return `${label}: ${res.summary.trim()}`;
  if (typeof res.message === 'string' && res.message.trim()) return `${label}: ${res.message.trim()}`;
  const parts = [];
  for (const [k, word] of [
    ['started', 'started'], ['ran', 'ran'], ['queued', 'queued'],
    ['pruned', 'pruned'], ['removed', 'removed'], ['synced', 'synced'],
    ['pushed', 'pushed'], ['filed', 'filed'], ['published', 'published'],
  ]) {
    if (typeof res[k] === 'number') parts.push(`${res[k]} ${word}`);
    else if (Array.isArray(res[k])) parts.push(`${res[k].length} ${word}`);
  }
  return parts.length ? `${label}: ${parts.join(', ')}` : `${label}: done`;
}

/** Recent `job-<name>` events for `(repo, jobName)`, newest first. */
function jobEventsFor(events = [], repo, jobName) {
  const target = `job-${jobName}`;
  return (events || [])
    .filter((ev) => ev?.repo === repo && ev?.kind === target)
    .sort((a, b) => (Number(b.ts) || 0) - (Number(a.ts) || 0) || (Number(b.seq) || 0) - (Number(a.seq) || 0));
}

// Setup / Gaps registry normalization (ratchet S3: GET /api/v1/setup, status.setup, or setup-scanned events).
const GAP_CLOSED_RE = /^(closed|resolved|fixed|ok|pass(?:ed)?|done|absent)$/i;
const GAP_OPT_RE = /^(listed|optional|info|advisory)$/i;
const GAP_STATUS_ORDER = { open: 0, filed: 1, optional: 2 };

/** Parse a gap's scope: `"repo"` / `"tool"` or serde enum `{ Tool: { tool, fleet } }` / `{ type: "tool", ... }`. */
function parseGapScope(raw, g = {}) {
  const obj = raw && typeof raw === 'object' ? raw : null;
  const toolObj = obj?.Tool && typeof obj.Tool === 'object' ? obj.Tool
    : obj?.tool && typeof obj.tool === 'object' ? obj.tool
    : null;
  const tag = String(toolObj ? 'tool' : obj ? (obj.type ?? obj.kind ?? obj.scope ?? (obj.Repo != null || obj.repo != null ? 'repo' : '')) : (raw ?? '')).trim().toLowerCase();
  if (tag !== 'tool') return { scope: 'repo', tool: '', targetFleet: '' };
  const tool = String(toolObj?.tool ?? obj?.tool ?? g.tool ?? g.feature ?? '').trim();
  const targetFleet = String(toolObj?.fleet ?? obj?.fleet ?? g.tool_fleet ?? g.target_fleet ?? '').trim();
  return { scope: 'tool', tool, targetFleet };
}

/** Resolve a gap's linked issue from explicit API fields or a matching open `setup: <repo> <item>` issue. */
function parseGapIssue(g, defaultRepo, issues = []) {
  const raw = g?.issue ?? g?.issue_number ?? g?.linked_issue;
  let repo = String(g?.issue_repo ?? defaultRepo ?? '').trim();
  let number = 0;
  let url = String(g?.issue_url ?? g?.url ?? '').trim();
  let title = '';
  let state = 'open';
  if (raw && typeof raw === 'object') {
    number = posInt(raw.number ?? raw.issue ?? raw.id);
    repo = String(raw.repo ?? repo).trim();
    url = String(raw.url ?? raw.html_url ?? url).trim();
    title = String(raw.title ?? '').trim();
    state = String(raw.state ?? 'open').trim();
  } else if (typeof raw === 'string') {
    const ref = /^([^#\s]+)#(\d+)$/.exec(raw.trim());
    if (ref) { repo = ref[1]; number = posInt(ref[2]); }
    else number = posInt(raw.trim().replace(/^#/, ''));
  } else {
    number = posInt(raw);
  }
  if (number > 0) return { repo: repo || defaultRepo, number, url, title, state };
  if (Array.isArray(issues) && issues.length && defaultRepo) {
    const keys = [g?.id, g?.gap].map((x) => String(x ?? '').trim().toLowerCase()).filter(Boolean);
    const want = new Set(keys.map((k) => `setup: ${defaultRepo.toLowerCase()} ${k}`));
    const hit = issues.find((it) => it?.repo === defaultRepo && want.has(String(it.title ?? '').trim().toLowerCase()));
    if (hit && posInt(hit.number)) {
      return { repo: hit.repo, number: Number(hit.number), url: String(hit.url || ''), title: String(hit.title || ''), state: String(hit.state || 'open') };
    }
  }
  return null;
}

/** Normalize one raw setup gap record into a consistent shape; closed/resolved entries get `status: 'closed'`. */
function normalizeGap(raw, fallbackRepo = '', issues = [], fallbackTs = null) {
  if (!raw || typeof raw !== 'object') return null;
  const gap = String(raw.gap ?? raw.message ?? raw.title ?? raw.summary ?? raw.description ?? raw.id ?? '').trim();
  if (!gap) return null;
  const id = String(raw.id ?? raw.key ?? gap).trim();
  const fix = String(raw.fix ?? raw.hint ?? raw.remediation ?? '').trim();
  const feature = String(raw.feature ?? raw.category ?? raw.kind ?? '').trim();
  const { scope, tool, targetFleet } = parseGapScope(raw.scope, raw);
  const repo = String(raw.repo ?? raw.fleet ?? fallbackRepo ?? '').trim()
    || (scope === 'tool' ? (targetFleet || (tool ? `tool:${tool}` : 'tools')) : 'fleet');
  const issueRepo = scope === 'tool' && targetFleet ? targetFleet : repo;
  const issue = parseGapIssue({ ...raw, id, gap }, issueRepo, issues);
  const rawStatus = String(raw.status ?? raw.state ?? '').trim().toLowerCase();
  if (GAP_CLOSED_RE.test(rawStatus)) {
    return { id, gap, fix, feature: feature || tool, scope, tool, targetFleet, repo, required: false, status: 'closed', issue, scannedAt: epochSecs(raw.scanned_at ?? raw.ts ?? raw.at ?? fallbackTs) };
  }
  const required = !(raw.required === false || GAP_OPT_RE.test(rawStatus));
  const status = !required ? 'optional' : (rawStatus === 'filed' || issue != null) ? 'filed' : 'open';
  const scannedAt = epochSecs(raw.scanned_at ?? raw.ts ?? raw.at ?? fallbackTs);
  return { id, gap, fix, feature: feature || tool, scope, tool, targetFleet, repo, required, status, issue, scannedAt };
}

/** Derive a setup payload from the newest `setup-scanned` event per repo when `/api/v1/setup` is absent. */
function setupFromEvents(events = []) {
  const latest = new Map();
  for (const ev of events || []) {
    if (ev?.kind !== 'setup-scanned' || !ev.repo) continue;
    const prev = latest.get(ev.repo);
    const newer = !prev || (Number(ev.seq) || 0) > (Number(prev.seq) || 0)
      || ((Number(ev.seq) || 0) === (Number(prev.seq) || 0) && (Number(ev.ts) || 0) > (Number(prev.ts) || 0));
    if (newer) latest.set(ev.repo, ev);
  }
  if (!latest.size) return null;
  return {
    repos: [...latest.values()].map((ev) => ({
      repo: ev.repo,
      scanned_at: ev.ts,
      gaps: Array.isArray(ev.data?.gaps) ? ev.data.gaps : [],
    })),
  };
}

/**
 * Normalize Drover's setup / gap registry (`GET /api/v1/setup`, `status.setup`, or `setup-scanned` events)
 * into repo-grouped open gaps with counts and scan timestamp. Returns `available: false` when absent.
 */
function normalizeSetup(raw, { status = null, events = [], issues = [] } = {}) {
  const src = raw ?? status?.setup ?? setupFromEvents(events);
  if (!src || typeof src !== 'object') {
    return { available: false, scannedAt: null, scannedRepos: 0, total: 0, required: 0, optional: 0, toolCount: 0, repoCount: 0, groups: [], gaps: [] };
  }
  let scannedAt = epochSecs(src.scanned_at ?? src.ts ?? src.at ?? src.last_scan);
  const bumpTs = (v) => { const t = epochSecs(v); if (t != null && (scannedAt == null || t > scannedAt)) scannedAt = t; return t; };
  const scannedRepos = new Set();
  const repoTs = new Map();
  const rawList = [];
  const pushBucket = (name, entry) => {
    const repo = String(name || entry?.repo || entry?.name || entry?.fleet || '').trim();
    if (repo) scannedRepos.add(repo);
    const ts = bumpTs(entry?.scanned_at ?? entry?.ts ?? entry?.at ?? entry?.last_scan);
    if (repo && ts != null) repoTs.set(repo, Math.max(repoTs.get(repo) || 0, ts));
    const list = Array.isArray(entry) ? entry : Array.isArray(entry?.gaps) ? entry.gaps : [];
    for (const item of list) rawList.push({ item, repo, ts });
  };
  const ingestCollection = (col) => {
    if (Array.isArray(col)) {
      for (const el of col) {
        if (el && typeof el === 'object' && Array.isArray(el.gaps)) pushBucket('', el);
        else rawList.push({ item: el, repo: '', ts: null });
      }
    } else if (col && typeof col === 'object') {
      for (const [k, v] of Object.entries(col)) pushBucket(k, v);
    }
  };
  if (Array.isArray(src)) {
    ingestCollection(src);
  } else {
    for (const key of ['repos', 'fleets', 'by_repo']) if (src[key] != null) ingestCollection(src[key]);
    if (Array.isArray(src.gaps)) ingestCollection(src.gaps);
    if (Array.isArray(src.tool_gaps)) {
      for (const el of src.tool_gaps) rawList.push({ item: el && typeof el === 'object' && !el.scope ? { ...el, scope: 'tool' } : el, repo: '', ts: null });
    }
  }
  const seen = new Set();
  const gaps = [];
  for (const { item, repo, ts } of rawList) {
    const g = normalizeGap(item, repo, issues, ts);
    if (!g || g.status === 'closed') continue;
    bumpTs(g.scannedAt);
    const dedupe = `${g.repo}|${g.scope}|${g.tool}|${g.id}|${g.gap}`;
    if (seen.has(dedupe)) continue;
    seen.add(dedupe);
    gaps.push(g);
  }
  const byRepo = new Map();
  for (const g of gaps) {
    if (!byRepo.has(g.repo)) byRepo.set(g.repo, []);
    byRepo.get(g.repo).push(g);
  }
  const groups = [...byRepo.entries()].map(([repo, list]) => {
    list.sort((a, b) => (GAP_STATUS_ORDER[a.status] - GAP_STATUS_ORDER[b.status])
      || ((a.scope === 'tool' ? 1 : 0) - (b.scope === 'tool' ? 1 : 0))
      || a.feature.localeCompare(b.feature)
      || a.gap.localeCompare(b.gap));
    const req = list.filter((x) => x.required).length;
    const latestTs = list.reduce((m, x) => (x.scannedAt != null && (m == null || x.scannedAt > m) ? x.scannedAt : m), repoTs.get(repo) ?? null);
    return { repo, scannedAt: latestTs, required: req, optional: list.length - req, gaps: list };
  }).sort((a, b) => (b.required - a.required) || (b.gaps.length - a.gaps.length) || a.repo.localeCompare(b.repo));
  const required = gaps.filter((g) => g.required).length;
  return {
    available: true,
    scannedAt,
    scannedRepos: Math.max(scannedRepos.size, groups.length),
    total: gaps.length,
    required,
    optional: gaps.length - required,
    toolCount: gaps.filter((g) => g.scope === 'tool').length,
    repoCount: groups.length,
    groups,
    gaps,
  };
}

/** Filter normalized setup groups by `'all' | 'required' | 'tool'`, omitting empty groups. */
function filterSetupGroups(setup, filter = 'all') {
  const groups = setup?.groups || [];
  if (filter === 'all') return groups;
  const keep = filter === 'required' ? (g) => g.required : filter === 'tool' ? (g) => g.scope === 'tool' : () => true;
  return groups.map((grp) => {
    const list = grp.gaps.filter(keep);
    if (!list.length) return null;
    const req = list.filter((x) => x.required).length;
    return { ...grp, required: req, optional: list.length - req, gaps: list };
  }).filter(Boolean);
}

// ---- #48: rich lane telemetry, recent done (24h/72h/7d), backlog filtering, verdict history ----
const DONE_WINDOWS = [24, 72, 168];
const LIVE_CONTROL_STATES = new Set([
  'starting', 'running', 'working', 'idle', 'asleep',
  'blocked', 'needs', 'waiting-ask', 'waiting-approval', 'rate-limited',
]);

function normalizeDoneHours(v) {
  const n = Number(v);
  return DONE_WINDOWS.includes(n) ? n : 24;
}

function doneWindowLabel(hours) {
  const h = normalizeDoneHours(hours);
  return h === 168 ? '7d' : `${h}h`;
}

/** Compact relative age from Unix s / ms / ISO timestamp: `45s`, `12m`, `2h 15m`, `3d`, else ''. */
function fmtAge(tsSec, nowSec = Math.floor(Date.now() / 1000)) {
  const ts = epochSecs(tsSec);
  if (ts == null) return '';
  const diff = Math.max(0, nowSec - ts);
  if (diff < 60) return `${diff}s`;
  const m = Math.floor(diff / 60);
  if (m < 60) return `${m}m`;
  const h = Math.floor(m / 60);
  const remM = m % 60;
  if (h < 24) return remM > 0 ? `${h}h ${remM}m` : `${h}h`;
  return `${Math.floor(h / 24)}d`;
}

/** Tokens/sec telemetry badge text (`42 tok/s`, `8.5 tok/s`), else ''. */
function fmtTokS(v) {
  if (v == null || v === '') return '';
  const n = Number(v);
  if (!Number.isFinite(n) || n <= 0) return '';
  return n >= 100 || Number.isInteger(n) ? `${Math.round(n)} tok/s` : `${n.toFixed(1)} tok/s`;
}

/** Memory usage from bytes (`512M`, `1.4G`), else ''. */
function fmtBytes(v) {
  if (v == null || v === '') return '';
  const n = Number(v);
  if (!Number.isFinite(n) || n <= 0) return '';
  if (n >= 1024 ** 3) return `${(n / (1024 ** 3)).toFixed(1)}G`;
  if (n >= 1024 ** 2) return `${Math.round(n / (1024 ** 2))}M`;
  if (n >= 1024) return `${Math.round(n / 1024)}K`;
  return `${Math.round(n)}B`;
}

/** Normalize LaneInfo telemetry + matching queue row (gracefully handles missing fields). */
function laneTelemetry(lane, q = null, nowSec = Math.floor(Date.now() / 1000)) {
  const rawProv = String(lane?.provider || lane?.acp || lane?.agent || '').trim();
  const prov = providerShort(rawProv);
  const rawAcct = String(lane?.account || '').trim();
  let providerAccount = '';
  if (rawAcct.includes('/')) {
    const i = rawAcct.indexOf('/');
    providerAccount = `${providerShort(rawAcct.slice(0, i))}/${rawAcct.slice(i + 1)}`;
  } else if (prov && rawAcct) {
    providerAccount = `${prov}/${rawAcct}`;
  } else {
    providerAccount = prov || rawAcct;
  }
  const state = String(lane?.state || '').trim();
  const cpuRaw = lane?.cpu_pct;
  const cpuNum = cpuRaw != null && cpuRaw !== '' ? Number(cpuRaw) : NaN;
  const exitRaw = lane?.exit;
  const exitNum = exitRaw != null && exitRaw !== '' ? Number(exitRaw) : NaN;
  return {
    provider: prov,
    account: rawAcct,
    providerAccount,
    model: String(lane?.model || '').trim(),
    effort: String(lane?.effort || lane?.reasoning_effort || '').trim(),
    tokS: fmtTokS(lane?.tok_s ?? lane?.toks_per_sec),
    age: fmtAge(lane?.since ?? lane?.started_at, nowSec),
    prNumber: posInt(lane?.pr_number ?? q?.pr_number),
    prUrl: String(lane?.pr_url || q?.pr_url || '').trim(),
    branch: String(lane?.branch || '').trim(),
    rss: fmtBytes(lane?.rss_bytes),
    cpu: Number.isFinite(cpuNum) && cpuNum >= 0 ? `${Math.round(cpuNum)}% cpu` : '',
    role: String(lane?.role || 'lane').trim(),
    exit: Number.isFinite(exitNum) ? exitNum : null,
    state,
    live: LIVE_CONTROL_STATES.has(state.toLowerCase()) && !Number.isFinite(exitNum),
  };
}

const LANE_ROLE_ALIASES = { rev: 'review', arch: 'architect' };
const KNOWN_LANE_ROLES = new Set(['impl', 'fix', 'review', 'rev', 'design', 'architect', 'arch', 'spike', 'verify', 'check', 'checking', 'gate', 'job']);

/** Normalize a lane role string (`rev` → `review`, `arch` → `architect`); returns '' for empty or generic `'lane'`. */
function normalizeLaneRole(role) {
  const r = String(role || '').trim().toLowerCase();
  if (!r || r === 'lane') return '';
  return LANE_ROLE_ALIASES[r] || r;
}

/** Parse a scheduled job lane name (`drv-<repo>-job-<job>`) into `{ repo, job }`, or null. */
function parseJobLaneName(name, repoHint = '') {
  const raw = String(name || '').trim();
  if (!raw) return null;
  const hint = String(repoHint || '').trim();
  if (hint) {
    const prefix = `drv-${hint}-job-`;
    if (raw.startsWith(prefix) && raw.length > prefix.length) {
      return { repo: hint, job: raw.slice(prefix.length) };
    }
  }
  const m = /^drv-(.+?)-job-(.+)$/.exec(raw);
  if (m && m[1] && m[2]) return { repo: m[1], job: m[2] };
  return null;
}

/** Parse a drover issue lane name (`drv-<repo>-<issue>-<role>`) into `{ repo, issue, role }`, or null. */
function parseIssueLaneName(name, repoHint = '', issueHint = 0) {
  const raw = String(name || '').trim();
  if (!raw.startsWith('drv-')) return null;
  const hintRepo = String(repoHint || '').trim();
  const hintIssue = posInt(issueHint);
  if (hintRepo && hintIssue > 0) {
    const prefix = `drv-${hintRepo}-${hintIssue}-`;
    if (raw.startsWith(prefix) && raw.length > prefix.length) {
      return { repo: hintRepo, issue: hintIssue, role: normalizeLaneRole(raw.slice(prefix.length)) };
    }
  }
  if (hintIssue > 0) {
    const m = new RegExp(`^drv-(.+)-${hintIssue}(?:-([A-Za-z][A-Za-z0-9_-]*))?$`).exec(raw);
    if (m && m[1]) return { repo: m[1], issue: hintIssue, role: normalizeLaneRole(m[2]) };
  }
  const m = /^drv-(.+)-(\d+)-([A-Za-z][A-Za-z0-9_-]*)$/.exec(raw);
  if (m && m[1] && posInt(m[2]) > 0 && KNOWN_LANE_ROLES.has(m[3].toLowerCase())) {
    return { repo: m[1], issue: posInt(m[2]), role: normalizeLaneRole(m[3]) };
  }
  return null;
}

/** Look up an issue's title from queue entry, prebuilt map, queue list, issues list, or status/recent_done. */
function lookupLaneIssueTitle(repo, issue, { q = null, queue = [], issues = [], status = null, recentDone = [], titlesByKey = null } = {}) {
  const r = String(repo || '').trim();
  const num = posInt(issue);
  if (!r || !num) return '';
  const qt = String(q?.title || '').trim();
  if (qt) return qt;
  if (titlesByKey && typeof titlesByKey.get === 'function') {
    const hit = String(titlesByKey.get(queueKey(r, num)) || '').trim();
    if (hit) return hit;
  }
  const picked = pickQueueEntry(queue, r, num);
  if (picked?.title && String(picked.title).trim()) return String(picked.title).trim();
  for (const list of [issues, recentDone, status?.recent_done, status?.queue, status?.issues]) {
    if (!Array.isArray(list)) continue;
    for (const it of list) {
      if (it?.repo === r && posInt(it?.issue ?? it?.number) === num) {
        const t = String(it?.title || '').trim();
        if (t) return t;
      }
    }
  }
  return '';
}

/**
 * Structured display model for `[lanes]` rows (no redundant `drv-*` prefix or duplicate `repo#issue`):
 * - Issue lane (`issue > 0`): `{ kind: 'issue', repo, issue, job: '', title, role, rawName }`
 * - Scheduled job lane (`issue == 0` / `drv-<repo>-job-<job>`): `{ kind: 'job', repo, issue: 0, job, title: '', role: 'job', rawName }`
 * - Non-drover / fallback lane: `{ kind: 'fallback', repo, issue: 0, job: '', title: '', role, rawName }`
 */
function laneDisplay(lane, opts = {}) {
  const rawName = String(lane?.name || '').trim();
  const repoField = String(lane?.repo || '').trim();
  const rawIssue = lane?.issue;
  const explicitZeroIssue = rawIssue === 0 || rawIssue === '0';
  const issueNum = posInt(rawIssue);
  const explicitRole = normalizeLaneRole(lane?.role);

  if (issueNum > 0) {
    const parsed = parseIssueLaneName(rawName, repoField, issueNum);
    const repo = repoField || parsed?.repo || '';
    if (repo) {
      const title = String(lane?.title || '').trim() || lookupLaneIssueTitle(repo, issueNum, opts);
      const role = explicitRole || parsed?.role || '';
      return { kind: 'issue', repo, issue: issueNum, job: '', title, role, rawName };
    }
  }

  const jobParsed = parseJobLaneName(rawName, repoField);
  if (jobParsed) {
    return { kind: 'job', repo: jobParsed.repo, issue: 0, job: jobParsed.job, title: '', role: 'job', rawName };
  }
  const jobField = String(lane?.job || '').trim();
  if (repoField && jobField) {
    return { kind: 'job', repo: repoField, issue: 0, job: jobField, title: '', role: 'job', rawName };
  }

  if (!explicitZeroIssue) {
    const parsed = parseIssueLaneName(rawName, repoField, 0);
    if (parsed) {
      const repo = repoField || parsed.repo;
      const title = String(lane?.title || '').trim() || lookupLaneIssueTitle(repo, parsed.issue, opts);
      const role = explicitRole || parsed.role || '';
      return { kind: 'issue', repo, issue: parsed.issue, job: '', title, role, rawName };
    }
  }

  return { kind: 'fallback', repo: repoField, issue: 0, job: '', title: '', role: explicitRole, rawName };
}

/**
 * Recently merged issues within `hours` (default 24h), newest first. Reads `recentDone` / `status.recent_done`,
 * merged queue entries, and `merged` events (deduped by repo#issue) so it works with both drover#96 and older servers.
 */
function recentDoneItems({ recentDone = [], status = null, queue = [], events = [], repoFilter = '', search = '', hours = 24, nowSec = Math.floor(Date.now() / 1000) } = {}) {
  const byKey = new Map();
  const add = (raw) => {
    const repo = String(raw?.repo || '').trim();
    const issue = posInt(raw?.issue ?? raw?.number);
    if (!repo || !issue) return;
    const item = {
      repo,
      issue,
      title: String(raw?.title || '').trim(),
      pr_number: posInt(raw?.pr_number ?? raw?.pr),
      pr_url: String(raw?.pr_url || '').trim(),
      issue_url: String(raw?.issue_url || raw?.url || '').trim(),
      merge_sha: String(raw?.merge_sha ?? raw?.sha ?? raw?.head_sha ?? '').trim(),
      merged_at: epochSecs(raw?.merged_at ?? raw?.ts ?? raw?.updated_at),
    };
    const key = queueKey(repo, issue);
    const prev = byKey.get(key);
    if (!prev) {
      byKey.set(key, item);
      return;
    }
    const newer = (item.merged_at || 0) >= (prev.merged_at || 0);
    const primary = newer ? item : prev;
    const fallback = newer ? prev : item;
    byKey.set(key, {
      repo,
      issue,
      title: primary.title || fallback.title,
      pr_number: primary.pr_number || fallback.pr_number,
      pr_url: primary.pr_url || fallback.pr_url,
      issue_url: primary.issue_url || fallback.issue_url,
      merge_sha: primary.merge_sha || fallback.merge_sha,
      merged_at: primary.merged_at ?? fallback.merged_at,
    });
  };
  for (const x of Array.isArray(recentDone) ? recentDone : []) add(x);
  for (const x of Array.isArray(status?.recent_done) ? status.recent_done : []) add(x);
  for (const q of Array.isArray(queue) ? queue : []) {
    if (q?.stage === 'merged') add(q);
  }
  for (const ev of Array.isArray(events) ? events : []) {
    if (ev?.kind !== 'merged') continue;
    const d = ev.data || {};
    add({
      repo: ev.repo,
      issue: ev.issue,
      title: d.title,
      pr_number: d.pr_number ?? d.pr,
      pr_url: d.pr_url,
      merge_sha: d.merge_sha ?? d.sha ?? d.head_sha,
      merged_at: ev.ts,
    });
  }
  const h = normalizeDoneHours(hours);
  const cutoff = nowSec - h * 3600;
  const qLower = String(search || '').trim().toLowerCase();
  return [...byKey.values()]
    .filter((d) => {
      if (repoFilter && d.repo !== repoFilter) return false;
      if (d.merged_at == null || d.merged_at < cutoff) return false;
      if (qLower) {
        const hay = `${d.repo}#${d.issue} ${d.title} ${d.pr_number ? `pr #${d.pr_number}` : ''} ${d.merge_sha}`.toLowerCase();
        if (!hay.includes(qLower)) return false;
      }
      return true;
    })
    .sort((a, b) => (b.merged_at || 0) - (a.merged_at || 0) || b.issue - a.issue);
}

/** Unqueued open issues for `repo` (for the [backlog] drawer), filtered by optional search text. */
function filterBacklogIssues(issues = [], queue = [], repo = '', search = '') {
  const excluded = queuedKeySet(queue);
  const excludedNums = repo ? null : new Set((Array.isArray(queue) ? queue : []).map((q) => Number(q?.issue)));
  const qLower = String(search || '').trim().toLowerCase();
  return (Array.isArray(issues) ? issues : []).filter((it) => {
    if (String(it.state || 'open').toLowerCase() === 'closed') return false;
    const num = Number(it.number);
    const itRepo = it.repo || repo;
    if (it.queued || (itRepo ? excluded.has(queueKey(itRepo, num)) : excludedNums.has(num))) return false;
    if (qLower) {
      const hay = `#${num} ${it.title || ''} ${(it.labels || []).join(' ')}`.toLowerCase();
      if (!hay.includes(qLower)) return false;
    }
    return true;
  });
}

/** Whether two verdict bodies represent the same review verdict (exact, whitespace-normalized, or shortened prefix). */
function verdictBodyMatches(a, b) {
  const norm = (s) => String(s || '').replace(/\s+/g, ' ').trim();
  const na = norm(a);
  const nb = norm(b);
  if (!na || !nb) return false;
  if (na === nb) return true;
  const trimEllipsis = (s) => s.replace(/(?:\.{3}|…)\s*$/, '').trim();
  const ba = trimEllipsis(na);
  const bb = trimEllipsis(nb);
  return (ba.length >= 8 && nb.startsWith(ba)) || (bb.length >= 8 && na.startsWith(bb));
}

/** Verdict history for repo#issue (newest first), combining `verdict` events with `q.last_verdict`. */
function issueVerdicts(q, events = [], repo = q?.repo, issue = q?.issue) {
  const num = Number(issue);
  const list = (Array.isArray(events) ? events : [])
    .filter((ev) => ev?.kind === 'verdict' && ev.repo === repo && Number(ev.issue) === num)
    .map((ev) => {
      const d = ev.data || {};
      const body = String(d.body ?? d.verdict ?? d.reason ?? '').trim();
      return {
        seq: Number(ev.seq) || 0,
        ts: epochSecs(ev.ts),
        actor: String(ev.actor || 'review'),
        body,
        pass: /^PASS\b/i.test(body),
        fail: /^FAIL\b/i.test(body),
        sha: String(d.head_sha || d.sha || '').trim(),
        pr: posInt(d.pr ?? d.pr_number),
      };
    })
    .filter((v) => v.body);
  const lv = String(q?.last_verdict || '').trim();
  if (lv) {
    const lvNorm = lv.replace(/\s+/g, ' ').trim();
    const lvIsBare = /^(?:PASS|FAIL)$/i.test(lvNorm);
    const qSha = String(q?.head_sha || '').trim();
    const dup = list.some((v) =>
      verdictBodyMatches(v.body, lv) ||
      (lvIsBare && qSha && v.sha === qSha && ((/^PASS$/i.test(lvNorm) && v.pass) || (/^FAIL$/i.test(lvNorm) && v.fail)))
    );
    if (!dup) {
      list.push({
        seq: 0,
        ts: null,
        actor: 'review',
        body: lv,
        pass: /^PASS\b/i.test(lv),
        fail: /^FAIL\b/i.test(lv),
        sha: qSha,
        pr: posInt(q?.pr_number),
      });
    }
  }
  list.sort((a, b) => (b.ts || 0) - (a.ts || 0) || (b.seq || 0) - (a.seq || 0));
  return list;
}

/** Extract any tracked queue items embedded in `/api/v1/status` (top-level or per-repo). */
function statusQueueItems(status) {
  if (!status || typeof status !== 'object') return [];
  const out = [];
  if (Array.isArray(status.queue_items)) out.push(...status.queue_items);
  if (Array.isArray(status.queue)) out.push(...status.queue);
  for (const r of Array.isArray(status.repos) ? status.repos : []) {
    if (Array.isArray(r?.queue_items)) {
      for (const it of r.queue_items) out.push(it?.repo ? it : { ...it, repo: r.name });
    }
  }
  return out;
}

/** Whether a tracked queue/issue item's PR is currently marked draft (checks item + `/api/v1/status` queue_items). */
function isPrDraft(item, status = null) {
  if (!item || typeof item !== 'object') return false;
  if (item.pr_draft === true) return true;
  const repo = String(item.repo || '').trim();
  const issue = posInt(item.issue ?? item.number);
  const prNum = posInt(item.pr_number);
  if (!repo || (!issue && !prNum)) return false;
  for (const sq of statusQueueItems(status)) {
    if (!sq || sq.pr_draft !== true || sq.repo !== repo) continue;
    if (issue && posInt(sq.issue) === issue) return true;
    if (prNum && posInt(sq.pr_number) === prNum) return true;
  }
  return false;
}

/** Normalize one `repo.external_prs` entry from `/api/v1/status`. */
function normalizeExternalPr(raw, repoName = '') {
  if (!raw || typeof raw !== 'object') return null;
  const repo = String(raw.repo || repoName || '').trim();
  const number = posInt(raw.number ?? raw.pr ?? raw.pr_number);
  if (!repo || !number) return null;
  return {
    repo,
    number,
    title: String(raw.title || '').trim(),
    head_branch: String(raw.head_branch ?? raw.branch ?? '').trim(),
    base_branch: String(raw.base_branch ?? '').trim(),
    draft: Boolean(raw.draft ?? raw.pr_draft),
    issue: posInt(raw.issue) || null,
    author: String(raw.author || '').trim(),
    url: String(raw.url || raw.pr_url || '').trim(),
    updated_at: epochSecs(raw.updated_at ?? raw.created_at),
    external: true,
    tracked: false,
  };
}

/**
 * Collect outside-agent PRs (`repo.external_prs`) and tracked active draft PRs (`pr_draft: true`),
 * deduplicated by `repo#pr`, filtered by `repoFilter` / `search`, and sorted with drafts first.
 */
function collectExternalAndDraftPrs({ status = null, queue = [], issues = [], repoFilter = '', search = '' } = {}) {
  const byKey = new Map();
  const issueByKey = new Map();
  for (const it of Array.isArray(issues) ? issues : []) {
    if (it?.repo && posInt(it?.number)) issueByKey.set(queueKey(it.repo, it.number), it);
  }
  for (const r of Array.isArray(status?.repos) ? status.repos : []) {
    for (const raw of Array.isArray(r?.external_prs) ? r.external_prs : []) {
      const pr = normalizeExternalPr(raw, r.name);
      if (pr) byKey.set(`${pr.repo}#${pr.number}`, pr);
    }
  }
  const trackedPool = [...activeQueueItems(queue), ...activeQueueItems(statusQueueItems(status))];
  for (const q of trackedPool) {
    const repo = String(q?.repo || '').trim();
    const prNum = posInt(q?.pr_number);
    if (!repo || !prNum) continue;
    const key = `${repo}#${prNum}`;
    const existing = byKey.get(key);
    const issue = posInt(q?.issue) || null;
    const iss = issue ? issueByKey.get(queueKey(repo, issue)) : null;
    const draft = Boolean(q?.pr_draft) || isPrDraft(q, status);
    if (existing) {
      existing.tracked = true;
      if (draft) existing.draft = true;
      if (!existing.issue && issue) existing.issue = issue;
      if (!existing.title) existing.title = String(iss?.title || q?.title || '').trim();
      if (!existing.url && q?.pr_url) existing.url = String(q.pr_url).trim();
    } else if (draft) {
      byKey.set(key, {
        repo,
        number: prNum,
        title: String(iss?.title || q?.title || '').trim(),
        head_branch: String(q?.head_branch || q?.branch || '').trim(),
        base_branch: String(q?.base_branch || '').trim(),
        draft: true,
        issue,
        author: '',
        url: String(q?.pr_url || '').trim(),
        updated_at: epochSecs(q?.updated_at),
        external: false,
        tracked: true,
      });
    }
  }
  const qLower = String(search || '').trim().toLowerCase();
  return [...byKey.values()]
    .filter((p) => {
      if (repoFilter && p.repo !== repoFilter) return false;
      if (qLower) {
        const hay = `${p.repo} #${p.number} pr #${p.number} ${p.issue ? `#${p.issue}` : ''} ${p.title} ${p.head_branch} ${p.base_branch} ${p.author} ${p.draft ? 'draft' : ''} ${p.external ? 'outside' : 'tracked'}`.toLowerCase();
        if (!hay.includes(qLower)) return false;
      }
      return true;
    })
    .sort((a, b) =>
      (b.draft ? 1 : 0) - (a.draft ? 1 : 0)
      || (b.external ? 1 : 0) - (a.external ? 1 : 0)
      || a.repo.localeCompare(b.repo)
      || (b.updated_at || 0) - (a.updated_at || 0)
      || a.number - b.number
    );
}

/** Tally `{ draft, outside, total }` counts from a normalized list of external/draft PRs. */
function tallyExternalPrs(items = []) {
  let draft = 0;
  let outside = 0;
  for (const p of Array.isArray(items) ? items : []) {
    if (p?.draft) draft++;
    else if (p?.external) outside++;
  }
  return { draft, outside, total: draft + outside };
}

/** Per-repo `{ draft, outside, total }` counts across all repos in `status` + active `queue`. */
function repoPrCounts(status = null, queue = []) {
  const byRepo = new Map();
  for (const p of collectExternalAndDraftPrs({ status, queue })) {
    let c = byRepo.get(p.repo);
    if (!c) {
      c = { draft: 0, outside: 0, total: 0 };
      byRepo.set(p.repo, c);
    }
    if (p.draft) c.draft++;
    else if (p.external) c.outside++;
    c.total = c.draft + c.outside;
  }
  return byRepo;
}

/** Compact non-zero pill parts (`draft N`, `outside M`) from a `{ draft, outside }` count object. */
function prCountParts(counts) {
  const parts = [];
  if (counts?.draft > 0) parts.push({ kind: 'draft', count: counts.draft, text: `draft ${counts.draft}` });
  if (counts?.outside > 0) parts.push({ kind: 'outside', count: counts.outside, text: `outside ${counts.outside}` });
  return parts;
}

/** REST path for marking a draft PR ready for review. */
function markPrReadyPath(repo, prNum) {
  return `/api/v1/repos/${encodeURIComponent(String(repo || '').trim())}/pulls/${posInt(prNum)}/ready`;
}

/** Request payload for adopting an outside PR into Drover's queue via `from_pr`. */
function adoptPrPayload(pr) {
  const body = {
    repo: String(pr?.repo || '').trim(),
    from_pr: posInt(pr?.number ?? pr?.pr_number),
    actor: 'ui',
  };
  const issue = posInt(pr?.issue);
  if (issue) body.issue = issue;
  return body;
}
// --- pure:end

if (!TABS.includes(state.tab)) state.tab = 'queue';

function relAge(tsSec) {
  return fmtAge(tsSec);
}

function dayBucket(tsSec) {
  const d = new Date(Number(tsSec) * 1000);
  const now = new Date();
  const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const startOfDay = new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const diffDays = Math.round((startOfToday - startOfDay) / 86400000);
  if (diffDays <= 0) return 'today';
  if (diffDays === 1) return 'yesterday';
  return d.toISOString().slice(0, 10);
}

let toastTimer = null;
function showToast(msg, tone = 'g') {
  const el = $('#toast');
  el.className = `msg ${tone}`;
  el.textContent = msg;
  el.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { el.hidden = true; }, 3500);
}

// A newer drover-ui build reloads the page (v1 `upgrade()`); typing defers it to the next focusout.
const typing = () => !!document.activeElement?.matches('input, textarea, select, [contenteditable]');
const builds = createBuildWatcher({
  reload: () => location.reload(),
  isTyping: typing,
  onDefer: () => showToast('new UI build: reloads when you finish typing', 'a'),
  onFocusOut: (fn) => document.addEventListener('focusout', () => setTimeout(fn), { once: true }),
  storage: sessionStorage,
});
// Fallback when drover sends no build signal: fingerprint the served UI files on load, on return to the tab, and
// every `drover.uiProbeSecs` seconds (default 300; 0 turns the timer off).
const probeSecs = Number(localStorage.getItem('drover.uiProbeSecs') || 300);
async function probeBuild() {
  if (document.hidden || builds.has('x-build') || builds.has('ui_build')) return;
  try {
    builds.seen('probe', await probeFingerprint(fetch));
  } catch {}
}

async function checkOk(r) {
  builds.seen('x-build', r.headers.get('x-build'));
  if (!r.ok) {
    let txt = `${r.status}`;
    try { const j = await r.json(); txt = j.error || txt; } catch {}
    throw new Error(txt);
  }
  return r;
}

async function api(path, opts = {}) {
  const r = await checkOk(await fetch(path, {
    cache: 'no-store',
    headers: opts.body ? { 'content-type': 'application/json' } : undefined,
    ...opts,
  }));
  return r.json();
}

async function fetchPrDiff(repo, prNum) {
  const r = await checkOk(await fetch(`/api/v1/repos/${encodeURIComponent(repo)}/prs/${prNum}/diff`, { cache: 'no-store' }));
  const ct = r.headers.get('content-type') || '';
  if (ct.includes('json')) {
    const j = await r.json();
    return typeof j === 'string' ? j : String(j?.diff ?? '');
  }
  const txt = await r.text();
  try {
    const j = JSON.parse(txt);
    if (j && typeof j === 'object' && 'diff' in j) return String(j.diff ?? '');
  } catch {}
  return txt;
}

async function copyText(text) {
  if (typeof navigator !== 'undefined' && navigator?.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {}
  }
  if (typeof document === 'undefined' || !document?.body) return false;
  const ta = document.createElement('textarea');
  ta.value = text;
  ta.setAttribute('readonly', '');
  ta.style.position = 'fixed';
  ta.style.opacity = '0';
  document.body.appendChild(ta);
  try {
    ta.select();
    return Boolean(document.execCommand?.('copy'));
  } catch {
    return false;
  } finally {
    ta.remove();
  }
}

async function applyScheme(id) {
  const def = SCHEMES.find((s) => s.id === id) || SCHEMES[0];
  state.scheme = def.id;
  localStorage.setItem('drover.scheme', def.id);
  try {
    const raw = await fetch(`/schemes/${def.file}`).then((r) => r.json());
    const obj = def.mode ? raw.schemes[def.mode] : raw;
    const cs = obj['color-scheme'] || 'dark';
    const toks = Object.entries(obj.tokens || {}).map(([k, v]) => `${k}:${v}`).join(';');
    $('#sch').textContent = `:root{color-scheme:${cs};${toks}}`;
    H.dataset.scheme = def.id;
    const meta = document.querySelector('meta[name=theme-color]');
    if (meta && obj.tokens?.['--bg']) meta.content = obj.tokens['--bg'];
  } catch (e) {
    console.warn('scheme load failed', e);
  }
}

async function applyPack(pack) {
  state.pack = PACKS.includes(pack) ? pack : 'farm';
  localStorage.setItem('drover.pack', state.pack);
  H.dataset.theme = state.pack;
  if (state.pack === 'terminal') {
    $('#sprites-host').innerHTML = '';
    state.themeJson = null;
    renderAll();
    return;
  }
  try {
    const [spritesText, themeJson] = await Promise.all([
      fetch(`/packs/${state.pack}/sprites.svg`).then((r) => (r.ok ? r.text() : '')),
      fetch(`/packs/${state.pack}/theme.json`).then((r) => (r.ok ? r.json() : null)),
    ]);
    const inner = spritesText.replace(/^[\s\S]*?<svg[^>]*>/i, '').replace(/<\/svg>\s*$/i, '');
    $('#sprites-host').innerHTML = inner;
    state.themeJson = themeJson;
  } catch (e) {
    console.warn('pack load failed', e);
  }
  renderAll();
}

function spriteBox(id) {
  const el = id ? document.getElementById(id) : null;
  return el?.getAttribute('data-box') || '0 0 132 100';
}

function lookStyle(idx = 0) {
  const looks = state.themeJson?.looks;
  if (!Array.isArray(looks) || !looks.length) return '';
  const obj = looks[Math.abs(idx) % looks.length] || {};
  return Object.entries(obj).map(([k, v]) => `${k}:${v}`).join(';');
}

function spriteIcon(key, fallbackAscii = '·', idx = 0) {
  if (state.pack === 'terminal') {
    return `<span class="rsg"><i class="rsa">${esc(fallbackAscii)}</i></span>`;
  }
  const id = state.themeJson?.row_sprites?.[key] || state.themeJson?.row_sprites?.queued || 'row-merged';
  const vb = spriteBox(id);
  const st = lookStyle(idx);
  return `<span class="rsg"><svg class="rsp" viewBox="${esc(vb)}" style="${esc(st)}"><use href="#${esc(id)}"></use></svg></span>`;
}

// v1 theme.ts moments: 2.4 s on a row that just arrived at one (merged hops, FAIL shakes, needs-you pulses);
// a rebuilt row resumes it via --mo-d; with no visible row the #mo mark plays instead. Terminal pack shows none.
const PLAYING = new Map();
let momentWas = null;
let momentSeq = null;

function rowsFor(key) {
  return [...document.querySelectorAll('#main [data-mo-key]')]
    .filter((r) => r.dataset.moKey.split(' ').includes(key));
}

function paintMoment(r, k, t0) {
  if (r.dataset.mo === k) return;
  r.dataset.mo = k;
  r.style.setProperty('--mo-d', `${t0 - Date.now()}ms`);
  const w = state.themeJson?.words?.[MOMENT_WORD[k]];
  if (!r.querySelector('.mot') && typeof w === 'string') {
    r.insertAdjacentHTML('beforeend', `<i class="mot">${esc(w)}${k === 'merged' ? '!' : ''}</i>`);
  }
}

function applyMoments() {
  PLAYING.forEach((m, key) => rowsFor(key).forEach((r) => paintMoment(r, m.k, m.t0)));
}

function momentOverlay(k) {
  const m = state.themeJson?.moments?.[k];
  const id = m?.sprite;
  if (!id || !document.getElementById(id)) return;
  let o = $('#mo');
  if (!o) {
    o = document.createElement('i');
    o.id = 'mo';
    document.body.append(o);
  }
  o.className = `mo-${String(m.anim || 'hop')}`;
  o.innerHTML = `<svg viewBox="${esc(spriteBox(id))}" aria-hidden="true"><use href="#${esc(id)}"></use></svg>`;
  o.hidden = false;
  clearTimeout(Number(o.dataset.t));
  o.dataset.t = String(setTimeout(() => { o.hidden = true; }, MOMENT_MS));
}

function playMoments(list) {
  if (state.pack === 'terminal') return;
  for (const { key, k } of uniqueMoments(list)) {
    const rows = rowsFor(key).filter((r) => r.offsetParent);
    if (!rows.length) { momentOverlay(k); continue; }
    const t0 = Date.now();
    PLAYING.set(key, { k, t0 });
    setTimeout(() => {
      if (PLAYING.get(key)?.t0 !== t0) return;
      PLAYING.delete(key);
      rowsFor(key).forEach((r) => { delete r.dataset.mo; r.querySelector('.mot')?.remove(); });
    }, MOMENT_MS);
  }
  applyMoments();
}

function trackMoments() {
  const now = momentSnapshot(state.queue, state.lanes, state.status?.open_asks || []);
  const found = [...diffMoments(momentWas, now), ...eventMoments(state.events, momentSeq)];
  momentWas = now;
  momentSeq = state.events.reduce((m, ev) => Math.max(m, Number(ev.seq) || 0), momentSeq ?? 0);
  playMoments(found);
}

let loading = false;
let doneReqSeq = 0;

async function fetchSetup({ quiet = false } = {}) {
  try {
    const r = await fetch('/api/v1/setup', { cache: 'no-store' });
    builds.seen('x-build', r.headers?.get?.('x-build'));
    if (r.status === 404 || r.status === 405 || r.status === 501) return null;
    if (!r.ok) {
      let txt = `${r.status}`;
      try { const j = await r.json(); txt = j.error || txt; } catch {}
      throw new Error(txt);
    }
    return await r.json();
  } catch (e) {
    if (quiet) return state.setupRaw;
    throw e;
  }
}

/** Soft-failing GET /api/v1/jobs so servers without the endpoint degrade gracefully without breaking refresh(). */
async function fetchJobs(fetchFn) {
  try {
    const fn = fetchFn || fetch;
    const r = await fn('/api/v1/jobs', { cache: 'no-store' });
    builds?.seen?.('x-build', r.headers?.get?.('x-build'));
    if (r.status === 404 || r.status === 405 || r.status === 501) {
      return { status: 'unsupported', jobs: [], error: '' };
    }
    if (!r.ok) {
      let txt = `${r.status}`;
      try { const j = await r.json(); txt = j.error || txt; } catch {}
      return { status: 'error', jobs: null, error: txt };
    }
    const data = await r.json();
    return { status: 'ok', jobs: normalizeJobsPayload(data), error: '' };
  } catch (e) {
    return { status: 'error', jobs: null, error: e?.message || 'unavailable' };
  }
}

function syncSetup() {
  state.setup = normalizeSetup(state.setupRaw, { status: state.status, events: state.events, issues: state.issues });
}

async function refresh(silent = false) {
  if (loading) return;
  loading = true;
  if (!silent) $('#ld').hidden = false;
  try {
    const doneHours = normalizeDoneHours(state.doneHours);
    const myDoneSeq = ++doneReqSeq;
    const [status, stats, issues, queueRes, events, lanes, setupRaw, jobsRes] = await Promise.all([
      api('/api/v1/status'),
      api('/api/v1/stats'),
      api('/api/v1/issues?open=true'),
      api(`/api/v1/queue?done_hours=${doneHours}`),
      api(`/api/v1/events?limit=${BOARD_EVENTS}`),
      api('/api/v1/lanes'),
      fetchSetup({ quiet: true }),
      fetchJobs(),
    ]);
    builds.seen('ui_build', status?.ui_build);
    state.status = status;
    state.stats = stats;
    state.issues = Array.isArray(issues) ? issues : [];
    let nextRecentDone = Array.isArray(status?.recent_done) ? status.recent_done : [];
    const hasServerRecent = Boolean(queueRes && !Array.isArray(queueRes) && Array.isArray(queueRes.recent_done));
    if (Array.isArray(queueRes)) {
      state.queue = queueRes;
    } else if (queueRes && typeof queueRes === 'object') {
      state.queue = Array.isArray(queueRes.items) ? queueRes.items
        : Array.isArray(queueRes.queue) ? queueRes.queue : [];
      if (hasServerRecent) nextRecentDone = queueRes.recent_done;
    } else {
      state.queue = [];
    }
    const doneStillCurrent = () => myDoneSeq === doneReqSeq && normalizeDoneHours(state.doneHours) === doneHours;
    let doneEvs = null;
    if (doneHours > 24 && !hasServerRecent && doneStillCurrent()) {
      doneEvs = await api('/api/v1/events?kind=merged&limit=250').catch(() => null);
    }
    if (doneStillCurrent()) {
      state.recentDone = nextRecentDone;
      if (doneHours > 24 && !hasServerRecent) {
        if (Array.isArray(doneEvs)) state.doneEvents = doneEvs;
      } else {
        state.doneEvents = [];
      }
    }
    state.events = Array.isArray(events) ? events : [];
    if (state.log.key) {
      const was = oldestSeq(state.log.events);
      state.log.events = foldLive(state.log.events, state.events);
      if (oldestSeq(state.log.events) !== was) Object.assign(state.log, { done: false, limit: 0 });
    }
    state.lanes = Array.isArray(lanes) ? lanes : [];
    state.setupRaw = setupRaw;
    syncSetup();
    if (jobsRes) {
      state.jobsStatus = jobsRes.status;
      state.jobsError = jobsRes.error || '';
      if (Array.isArray(jobsRes.jobs)) state.jobs = jobsRes.jobs;
    }
    if (typeof reconcileJobRunning === 'function') reconcileJobRunning();
    state.lastUpdate = Date.now();
    renderAll();
    if (!$('#sheet').hidden && document.querySelector('#sheet-body [data-setup-sheet]')) openSetupSheet();
    if (typeof refreshOpenJobSheet === 'function') refreshOpenJobSheet();
    trackMoments();
    refreshEpicClosed().then((changed) => { if (changed) renderAll(); });
  } catch (e) {
    showToast(`refresh failed: ${e.message}`, 'r');
  } finally {
    loading = false;
    $('#ld').hidden = true;
    syncHeader();
  }
}

async function refreshDone(hours) {
  const h = normalizeDoneHours(hours);
  const mySeq = ++doneReqSeq;
  let err = null;
  const qRes = await api(`/api/v1/queue?done_hours=${h}`).catch((e) => { err = err || e; return null; });
  if (mySeq !== doneReqSeq || normalizeDoneHours(state.doneHours) !== h) return;
  const hasServerRecent = Boolean(qRes && !Array.isArray(qRes) && Array.isArray(qRes.recent_done));
  let evs = null;
  if (h > 24 && !hasServerRecent) {
    evs = await api('/api/v1/events?kind=merged&limit=250').catch((e) => { err = err || e; return null; });
    if (mySeq !== doneReqSeq || normalizeDoneHours(state.doneHours) !== h) return;
  }
  if (hasServerRecent) state.recentDone = qRes.recent_done;
  if (h > 24 && !hasServerRecent) {
    if (Array.isArray(evs)) state.doneEvents = evs;
  } else {
    state.doneEvents = [];
  }
  const missingDoneData = qRes === null || (h > 24 && !Array.isArray(evs) && !hasServerRecent);
  if (err && missingDoneData) {
    showToast(`done ${doneWindowLabel(h)} fetch failed: ${err.message}`, 'r');
  }
  if (state.tab === 'queue') renderQueue();
}

// Closed epic members feed the `n/m merged` header count. Fetched only while some open issue carries
// an epic:<slug> label, and at most once per EPIC_CLOSED_MS, since it lists every closed issue.
const EPIC_CLOSED_MS = 60_000;
async function refreshEpicClosed() {
  if (!state.issues.some((it) => epicOf(it.labels))) {
    const had = state.closedIssues.length > 0;
    state.closedIssues = [];
    return had;
  }
  if (Date.now() - state.closedAt < EPIC_CLOSED_MS) return false;
  state.closedAt = Date.now();
  try {
    const all = await api('/api/v1/issues?open=false');
    state.closedIssues = (Array.isArray(all) ? all : [])
      .filter((it) => String(it.state || '').toLowerCase() === 'closed' && epicOf(it.labels));
    return true;
  } catch {
    return false;
  }
}

function saveEpicCollapsed() {
  localStorage.setItem('drover.epics-collapsed', JSON.stringify([...state.epicCollapsed]));
}

function syncHeader() {
  const dot = $('#dot');
  dot.className = state.live === 'on' ? 'g' : navigator.onLine ? 'a' : 'r';
  dot.title = state.live === 'on' ? 'live (SSE)' : 'reconnecting';
  $('#scb').setAttribute('aria-pressed', String(state.sceneOpen));
  if (state.lastUpdate) {
    const d = new Date(state.lastUpdate);
    const hm = d.toTimeString().slice(0, 5);
    const mins = Math.floor((Date.now() - state.lastUpdate) / 60000);
    $('#stale').textContent = `last update ${hm}${mins >= 1 ? ` · ${mins}m ago` : ''}`;
  }
  const openAsks = state.status?.open_asks?.length || 0;
  $('#nav-queue').innerHTML = openAsks > 0
    ? `queue<span class="n">·${openAsks}</span>`
    : 'queue';
  const navJobs = $('#nav-jobs');
  if (navJobs) {
    const runningJobs = (state.jobs || []).filter((j) => effectiveJobStatus(j, state.lanes, state.jobRunning).isRunning).length;
    navJobs.innerHTML = runningJobs > 0
      ? `jobs<span class="jrun">·${runningJobs}</span>`
      : 'jobs';
  }
  document.querySelectorAll('#nav a').forEach((a) => {
    a.classList.toggle('on', a.dataset.tab === state.tab);
  });
}

// v1 Needs-You ask cards: full question, every option inline, custom reply, later (snooze).
// Shared by #cards and the Scene `.hn` strip; drafts survive SSE re-renders.
const SNOOZE_KEY = 'drover.ask-snooze';
const askDrafts = new Map();
let askSnooze = {};
try { askSnooze = JSON.parse(localStorage.getItem(SNOOZE_KEY) || '{}') || {}; } catch { askSnooze = {}; }

function snoozeMins() {
  const n = Number(localStorage.getItem('drover.snooze-mins'));
  return Number.isFinite(n) && n > 0 ? n : 60;
}

function saveSnooze() {
  localStorage.setItem(SNOOZE_KEY, JSON.stringify(askSnooze));
}

function isSnoozed(ask, now = Date.now()) {
  return Number(askSnooze[ask.id] || 0) > now;
}

function splitAsks(asks, now = Date.now()) {
  const open = [];
  const later = [];
  for (const a of asks) (isSnoozed(a, now) ? later : open).push(a);
  return { open, later };
}

// Design / architect mockups: `images` are names (or {name, alt}) served by drover at
// /api/v1/asks/{id}/images/{name}; any other URL is ignored so an ask can't point off-origin.
function askImages(a) {
  return (Array.isArray(a.images) ? a.images : []).map((im) => {
    const name = String((im && typeof im === 'object' ? im.name : im) ?? '').trim();
    if (!name) return null;
    const alt = String((im && typeof im === 'object' && (im.alt || im.caption)) || name);
    return { name, alt, src: `/api/v1/asks/${encodeURIComponent(a.id)}/images/${encodeURIComponent(name)}` };
  }).filter(Boolean);
}

function askGalleryHtml(a) {
  const imgs = askImages(a);
  if (!imgs.length) return '';
  return `<div class="imgs ask-imgs" data-ask-gallery>${imgs.map((im, i) =>
    `<a href="${esc(im.src)}" data-ask-img="${i}" title="${esc(im.alt)}"><img src="${esc(im.src)}" alt="${esc(im.alt)}" loading="lazy"></a>`
  ).join('')}</div>`;
}

const APPROVAL_KINDS = ['design', 'architect'];
function isApprovalAsk(a) {
  return APPROVAL_KINDS.includes(String(a.kind || '').toLowerCase());
}

// The three approval verbs. When drover offered a matching option we answer with its number
// (so drover records its own label); otherwise we send the label as free text.
const APPROVAL_VERBS = [
  { verb: 'approve', label: 'Approve and continue', re: /^approve/i },
  { verb: 'revise', label: 'Request revisions', re: /^(request )?revis/i },
  { verb: 'park', label: 'Park issue', re: /^park/i },
];

function approvalChoice(a, verb, feedback = '') {
  const v = APPROVAL_VERBS.find((x) => x.verb === verb);
  if (!v) return '';
  const opts = a.options || [];
  const idx = opts.findIndex((o) => v.re.test(String(o).trim()));
  if (verb === 'revise') {
    const f = String(feedback ?? '').trim();
    return f ? `${idx >= 0 ? opts[idx] : v.label}: ${f}` : '';
  }
  return idx >= 0 ? String(idx + 1) : v.label;
}

function approvalCardHtml(a) {
  const ref = a.issue != null ? `${a.repo}#${a.issue}` : a.repo;
  const questions = (Array.isArray(a.questions) ? a.questions : Array.isArray(a.open_questions) ? a.open_questions : [])
    .map((q) => String(q ?? '').trim()).filter(Boolean);
  const summary = String(a.summary || '').trim();
  const extra = (a.options || [])
    .map((opt, idx) => ({ opt, idx }))
    .filter(({ opt }) => !APPROVAL_VERBS.some((v) => v.re.test(String(opt).trim())))
    .map(({ opt, idx }) => `<button type="button" class="pick" data-ask-opt="${idx + 1}"><span>${idx + 1}. ${esc(opt)}</span></button>`)
    .join('');
  return `
    <div class="card warn k-ask k-approve" data-ask-card="${esc(a.id)}">
      <div class="ch"><b>${esc(ref)}</b> <span class="tag needs">${esc(a.kind)}</span> ${askRoundTag(a)}<span class="m">${esc(relAge(a.created_at))}</span></div>
      <div class="txt"><b>${esc(a.question)}</b></div>
      ${summary ? `<div class="txt ask-sum">${esc(summary)}</div>` : ''}
      ${askGalleryHtml(a)}
      ${questions.length ? `<p class="sh">open questions (${questions.length})</p><ol class="ask-oq">${questions.map((q) => `<li>${esc(q)}</li>`).join('')}</ol>` : ''}
      ${a.spec ? `<details class="ask-spec"><summary>spec preview</summary><div class="body-md">${esc(a.spec)}</div></details>` : ''}
      <div class="choice">
        <button type="button" class="pick ok" data-ask-verb="approve"><span>Approve and continue</span></button>
        <form class="other" data-ask-reply data-ask-revise>
          <input name="other" type="text" placeholder="what to change…" autocomplete="off" value="${esc(askDrafts.get(a.id) || '')}">
          <button type="submit"><span>Request revisions</span></button>
        </form>
        <button type="button" class="pick" data-ask-verb="park"><span>Park issue</span></button>
        ${extra}
      </div>
      <div class="bar"><button type="button" data-ask-later><span>later</span></button></div>
    </div>`;
}

function askCardHtml(a) {
  if (isApprovalAsk(a)) return approvalCardHtml(a);
  const ref = a.issue != null ? `${a.repo}#${a.issue}` : a.repo;
  const opts = (a.options || []).map((opt, idx) =>
    `<button type="button" class="pick" data-ask-opt="${idx + 1}"><span>${idx + 1}. ${esc(opt)}</span></button>`
  ).join('');
  return `
    <div class="card warn k-ask" data-ask-card="${esc(a.id)}">
      <div class="ch"><b>${esc(ref)}</b> <span class="tag needs">${esc(a.kind || 'ask')}</span> ${askRoundTag(a)}<span class="m">${esc(relAge(a.created_at))}</span></div>
      <div class="txt">${esc(a.question)}</div>
      ${askGalleryHtml(a)}
      <div class="choice">
        ${opts}
        <form class="other" data-ask-reply>
          <input name="other" type="text" placeholder="other…" autocomplete="off" value="${esc(askDrafts.get(a.id) || '')}">
          <button type="submit"><span>send</span></button>
        </form>
      </div>
      <div class="bar"><button type="button" data-ask-later><span>later</span></button></div>
    </div>`;
}

async function answerAsk(id, choice) {
  const c = String(choice ?? '').trim();
  if (!c) return false;
  try {
    await api(`/api/v1/asks/${encodeURIComponent(id)}/answer`, {
      method: 'POST',
      body: JSON.stringify({ choice: c, actor: 'owner' }),
    });
    askDrafts.delete(id);
    if (document.querySelector?.('#sheet-body [data-ask-sheet]')) closeSheet();
    showToast('ask answered', 'g');
    refresh(true);
    return true;
  } catch (e) {
    showToast(`failed: ${e.message}`, 'r');
    return false;
  }
}

function snoozeAsk(id) {
  askSnooze[id] = Date.now() + snoozeMins() * 60000;
  saveSnooze();
  renderAll();
}

function unsnoozeAll() {
  askSnooze = {};
  saveSnooze();
  renderAll();
}

// Renders cards into `host` only when the set of asks changed, so a half-typed reply or focus
// is never clobbered by a live refresh; listeners are bound once per host.
function renderAskCards(host, asks, head = '') {
  const nowMin = Math.floor(Date.now() / 60000);
  const sig = head + '|' + asks.map((a) => `${a.id}:${nowMin - Math.floor(Number(a.created_at || 0) / 60)}:${askRoundTag(a)}`).join(',');
  if (host.dataset.sig === sig) return;
  const focused = document.activeElement?.closest?.('[data-ask-card]')?.dataset.askCard;
  host.dataset.sig = sig;
  host.innerHTML = head + asks.map(askCardHtml).join('');
  if (focused) {
    const inp = [...host.querySelectorAll('[data-ask-card]')].find((c) => c.dataset.askCard === focused)?.querySelector('input');
    if (inp) { inp.focus(); inp.setSelectionRange(inp.value.length, inp.value.length); }
  }
  if (host.dataset.bound) return;
  host.dataset.bound = '1';
  host.addEventListener('input', (e) => {
    const card = e.target.closest?.('[data-ask-card]');
    if (card && e.target.name === 'other') askDrafts.set(card.dataset.askCard, e.target.value);
  });
  host.addEventListener('submit', (e) => {
    const form = e.target.closest?.('[data-ask-reply]');
    if (!form) return;
    e.preventDefault();
    const card = form.closest('[data-ask-card]');
    const id = card.dataset.askCard;
    if (form.hasAttribute('data-ask-revise')) {
      const choice = approvalChoice(findAsk(id) || { options: [] }, 'revise', form.elements.other.value);
      if (!choice) return showToast('say what to revise first', 'a');
      return answerAsk(id, choice);
    }
    answerAsk(id, form.elements.other.value);
  });
  host.addEventListener('click', (e) => {
    const t = e.target instanceof Element ? e.target : null;
    const card = t?.closest('[data-ask-card]');
    const opt = t?.closest('[data-ask-opt]');
    const verb = t?.closest('[data-ask-verb]');
    if (card && (opt || verb)) {
      const id = card.dataset.askCard;
      const choice = opt ? opt.dataset.askOpt : approvalChoice(findAsk(id) || { options: [] }, verb.dataset.askVerb);
      card.classList.add('pending');
      answerAsk(id, choice).then((ok) => { if (!ok) card.classList.remove('pending'); });
      return;
    }
    if (card && t.closest('[data-ask-later]')) return snoozeAsk(card.dataset.askCard);
    if (t?.closest('[data-ask-jump]')) {
      host.querySelector('[data-ask-card]')?.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
      return;
    }
    if (t?.closest('[data-ask-unsnooze]')) unsnoozeAll();
  });
}

function renderAsksBanner() {
  const asks = state.status?.open_asks || [];
  const live = new Set(asks.map((a) => a.id));
  let pruned = false;
  for (const id of Object.keys(askSnooze)) {
    if (!live.has(id) || Number(askSnooze[id]) <= Date.now()) { delete askSnooze[id]; pruned = true; }
  }
  for (const id of askDrafts.keys()) if (!live.has(id)) askDrafts.delete(id);
  if (pruned) saveSnooze();
  const { open, later } = splitAsks(asks);
  const host = $('#cards');
  if (!asks.length) {
    host.dataset.sig = '';
    host.innerHTML = '';
    return;
  }
  const head = `<div class="chips ny">` +
    (open.length ? `<button type="button" class="on" data-ask-jump><span>needs you ${open.length}</span></button>` : '') +
    (later.length ? `<button type="button" data-ask-unsnooze><span>later ${later.length} · show</span></button>` : '') +
    `</div>`;
  renderAskCards(host, open, head);
}

function findAsk(id) {
  return (state.status?.open_asks || []).find((a) => a.id === id) || null;
}

// Full-screen lightbox over a card's mockup gallery (v1 #iv): prev/next, tap image to zoom
// to natural size (scroll to pan), open original, Esc / backdrop / close to dismiss.
let lightbox = null;

function lightboxHtml(imgs, idx, zoom = false) {
  const im = imgs[idx];
  const many = imgs.length > 1;
  return `
    <img src="${esc(im.src)}" alt="${esc(im.alt)}" class="${zoom ? 'zoom' : ''}" data-iv-zoom>
    <div class="bar">
      ${many ? `<button type="button" data-iv-step="-1" aria-label="previous"><span>‹</span></button>` : ''}
      <span class="m">${many ? `${idx + 1}/${imgs.length} · ` : ''}${esc(im.alt)}</span>
      ${many ? `<button type="button" data-iv-step="1" aria-label="next"><span>›</span></button>` : ''}
      <button type="button" data-iv-zoom><span>${zoom ? 'fit' : 'zoom'}</span></button>
      <a href="${esc(im.src)}" target="_blank" rel="noopener">open</a>
      <button type="button" data-iv-close><span>close</span></button>
    </div>`;
}

function drawLightbox() {
  const { el, imgs, idx, zoom } = lightbox;
  el.classList.toggle('zoom', zoom);
  el.innerHTML = lightboxHtml(imgs, idx, zoom);
}

function openLightbox(imgs, idx = 0) {
  if (!imgs.length) return;
  closeLightbox();
  const el = document.createElement('div');
  el.id = 'iv';
  el.setAttribute('role', 'dialog');
  el.setAttribute('aria-modal', 'true');
  el.addEventListener('click', (e) => {
    const t = e.target instanceof Element ? e.target : null;
    if (!t || t === el || t.closest('[data-iv-close]')) return closeLightbox();
    const step = t.closest('[data-iv-step]');
    if (step) return stepLightbox(Number(step.dataset.ivStep));
    if (t.closest('[data-iv-zoom]')) { lightbox.zoom = !lightbox.zoom; drawLightbox(); }
  });
  document.body.appendChild(el);
  lightbox = { el, imgs, idx: Math.min(Math.max(0, idx), imgs.length - 1), zoom: false };
  drawLightbox();
}

function stepLightbox(d) {
  if (!lightbox) return;
  const n = lightbox.imgs.length;
  lightbox.idx = (lightbox.idx + d + n) % n;
  lightbox.zoom = false;
  drawLightbox();
}

function closeLightbox() {
  if (!lightbox) return false;
  lightbox.el.remove();
  lightbox = null;
  return true;
}

function onGalleryClick(e) {
  const t = e.target instanceof Element ? e.target : null;
  const a = t?.closest('[data-ask-img]');
  if (!a) return;
  e.preventDefault();
  e.stopPropagation();
  const id = a.closest('[data-ask-card]')?.dataset.askCard;
  const ask = id ? findAsk(id) : null;
  const imgs = ask ? askImages(ask) : [...a.closest('[data-ask-gallery]').querySelectorAll('[data-ask-img]')]
    .map((x) => ({ src: x.getAttribute('href'), alt: x.title }));
  openLightbox(imgs, Number(a.dataset.askImg));
}

// Stage badges for queue and lane rows; architect / design / verify get their own colour.
const STAGE_TONES = { architect: 'p', design: 'c', verify: 'l', review: 'l', 'waiting-ask': 'a' };
function stageBadge(stage, extra = '') {
  const s = String(stage || '').trim();
  if (!s) return '';
  const tone = STAGE_TONES[s] || 'g';
  return `<span class="lbl stage s-${tone}" data-stage="${esc(s)}">${esc(s)}${extra}</span>`;
}

/** `round N/M` for an active / fixing / escalated entry; warns once the rounds are spent. */
function roundTag(q) {
  const r = roundInfo(q, state.status);
  return r ? `<span class="lbl${r.out ? ' paused' : ''}" data-round="${r.n}/${r.max}">round ${r.n}/${r.max}</span>` : '';
}

function askRoundTag(a) {
  if (a.issue == null) return '';
  const tag = roundTag(pickQueueEntry(state.queue, a.repo, a.issue));
  return tag ? `${tag} ` : '';
}

function anvilLink(kind, repo, n, url, sub = '') {
  let base = '';
  let pageHost = '';
  try { base = localStorage.getItem('drover.anvilUi') || ''; } catch {}
  try { pageHost = location.hostname || ''; } catch {}
  const r = (state.status?.repos || []).find((x) => x.name === repo);
  return anvilUiUrl(kind, repo, n, { url: url || r?.web_url || '', provider: r?.provider, slug: r?.slug, base, pageHost, sub });
}

function verdictBadge(v) {
  const s = String(v || '');
  if (s.startsWith('PASS')) return '<span class="lbl ok" data-verdict="pass">PASS</span>';
  if (s.startsWith('FAIL')) return `<span class="lbl bad" data-verdict="fail" title="${esc(s.slice(0, 200))}">FAIL</span>`;
  return '';
}

/**
 * Inline PR status: anvil-ui PR link, head SHA, latest checks chip, review verdict and (unless `ci: false`) CI chip.
 * Without a PR only the CI chip shows.
 */
function prInlineHtml(q, { ci = true } = {}) {
  const n = posInt(q?.pr_number);
  if (!n) return ci && q ? ciChipHtml(ciStatus(q, state.events || [])) : '';
  const href = anvilLink('pulls', q.repo, n, q.pr_url);
  const pr = href
    ? `<a class="lnk" href="${esc(href)}" target="_blank" rel="noopener" data-pr-link>PR #${n}</a>`
    : `<span class="lbl">PR #${n}</span>`;
  const draft = isPrDraft(q, state.status) ? '<span class="lbl draft" data-pr-draft>draft</span>' : '';
  const sha = q.head_sha ? `<span class="lbl" data-head-sha title="${esc(q.head_sha)}">@${esc(String(q.head_sha).slice(0, 7))}</span>` : '';
  const ck = latestChecks(state.events || [], q.repo, q.issue ?? q.number);
  const ckSha = String(ck?.data?.head_sha || '');
  const chip = ck && (!q.head_sha || !ckSha || ckSha === q.head_sha) ? checksChip(ck) : null;
  const checks = chip
    ? `<span class="lbl ${chip.pass ? 'ok' : 'bad'}" data-checks="${chip.pass ? 'pass' : 'fail'}"${chip.title ? ` title="${esc(chip.title)}"` : ''}>${esc(chip.text)}</span>`
    : '';
  return `${pr}${draft ? ` ${draft}` : ''} ${sha} ${checks} ${verdictBadge(q.last_verdict)} ${ci ? ciChipHtml(ciStatus(q, state.events || [])) : ''}`.replace(/\s+$/, '');
}

const CI_TONE_CLASS = { pass: 'ok', fail: 'bad', pending: 'paused', neutral: 'skip' };
const CI_MARK = { pass: '✓', fail: '✗', pending: '…', neutral: '–' };
/** Compact GitHub Actions / nightly chip; a link when the run has a URL. */
function ciChipHtml(ci) {
  if (!ci) return '';
  const text = `${esc(ci.name)} ${CI_MARK[ci.tone]}`;
  const attrs = `class="lbl ${CI_TONE_CLASS[ci.tone]}" data-ci="${ci.tone}" title="${esc(`${ci.name}: ${ci.state}`)}"`;
  return /^https?:\/\//i.test(ci.url)
    ? `<a ${attrs} href="${esc(ci.url)}" target="_blank" rel="noopener">${text}</a>`
    : `<span ${attrs}>${text}</span>`;
}

/**
 * The issue sheet's stage bar; arch / design buttons with saved notes reveal them below. `loop` (loopInfo) adds a
 * `↻ ×N/M` pill after checks for the checks ↔ review rounds.
 */
function stepperHtml(steps, loop = null) {
  if (!steps?.length) return '';
  const MARK = { done: '✓ ', fail: '✗ ', skip: '– ' };
  const items = steps.map((s, i) => {
    const inner = `${MARK[s.status] || ''}${esc(s.label)}`;
    const cls = `wf-s wf-${s.status}`;
    const step = s.note
      ? `<button type="button" class="${cls}" data-step="${esc(s.id)}" data-step-status="${s.status}" aria-expanded="false"><span>${inner}</span></button>`
      : `<span class="${cls}" data-step="${esc(s.id)}" data-step-status="${s.status}">${inner}</span>`;
    const pill = loop && s.id === 'checking'
      ? `<span class="wf-loop${loop.out ? ' wf-loop-out' : ''}" data-loop="${loop.n}/${loop.max}" title="checks ↔ review: round ${loop.n} of ${loop.max}">↻ ×${loop.n}/${loop.max}</span>`
      : '';
    return `${i ? '<i class="wf-a" aria-hidden="true">→</i>' : ''}${step}${pill}`;
  }).join('');
  const notes = steps.filter((s) => s.note)
    .map((s) => `<div class="wf-note body-md" data-step-note="${esc(s.id)}" hidden>${esc(s.note)}</div>`).join('');
  return `<div class="wf" data-stepper>${items}</div>${notes}`;
}

function bindStepper(root) {
  root.querySelectorAll('button[data-step]').forEach((b) => {
    b.addEventListener('click', () => {
      const note = root.querySelector(`[data-step-note="${b.dataset.step}"]`);
      if (!note) return;
      note.hidden = !note.hidden;
      b.setAttribute('aria-expanded', String(!note.hidden));
    });
  });
}

const PILL_CLASS = { fail: 'bad', ok: 'ok', cached: '', skip: 'skip' };
function gatePillHtml(p) {
  const tail = p.kind === 'cached' ? ' cached' : p.kind === 'skip' ? ' skip' : p.secs != null ? ` ${fmtSecs(p.secs)}` : '';
  const cls = PILL_CLASS[p.kind];
  return `<span class="lbl${cls ? ` ${cls}` : ''}" data-gate="${p.kind}">${p.kind === 'fail' ? '✗ ' : ''}${esc(p.id)}${tail}</span>`;
}

/** Gatekeeper breakdown card for one checks-pass / checks-fail event, with an expandable log tail. */
function gatesHtml(ev) {
  if (!ev) return '';
  const pass = ev.kind === 'checks-pass';
  const tail = String(ev.data?.tail || '').replace(/\s+$/, '');
  const g = parseGates(tail);
  const pills = gatePills(g);
  const bits = [];
  if (g.total) {
    bits.push(`${g.passed}/${g.total - g.skipped} passed`, `${g.failed} failed`);
    if (g.skipped) bits.push(`${g.skipped} skipped`);
  }
  if (g.secs != null) bits.push(fmtSecs(g.secs));
  if (g.total) bits.push(`cache ${g.cacheHit}%`);
  const sha = ev.data?.head_sha ? `@${String(ev.data.head_sha).slice(0, 7)}` : '';
  if (sha) bits.push(sha);
  if (ev.ts) bits.push(`${relAge(ev.ts)} ago`);
  const pr = posInt(ev.data?.pr);
  const lines = tail ? tail.split('\n').length : 0;
  return `
    <div class="gk" data-gates="${pass ? 'pass' : 'fail'}">
      <p class="sh ${pass ? 'g' : 'r'}">gatekeeper · checks ${pass ? 'pass' : 'fail'}${pr ? ` · PR #${pr}` : ''}</p>
      <p class="m" data-gate-stats>${esc(bits.join(' · '))}</p>
      ${pills.length ? `<p class="gk-f" data-gate-pills>${pills.map(gatePillHtml).join(' ')}</p>` : ''}
      ${tail ? `<details class="gk-log"><summary>log tail (${lines} lines)</summary><pre>${esc(tail)}</pre></details>` : ''}
    </div>`;
}

const holderLabel = (x) => (x.repo ? `${x.repo}${x.issue ? `#${x.issue}` : ''}` : x.lane);

/** Format one account/provider quota chip for the 1-line strip and Settings summary. */
function stripQuotaChip(label, a) {
  if (a.leftPct != null) {
    const tone = quotaTone(a.leftPct);
    return `<span class="${tone}" data-strip-provider="${esc(label)}" data-strip-left="${a.leftPct}">${esc(label)} ${a.leftPct}%</span>`;
  }
  const flag = a.signedOut ? ' signed out' : a.rateLimited ? ' limited' : a.ending ? ' ending' : '';
  const cls = a.tone === 'bad' ? 'r' : a.tone === 'warn' ? 'a' : a.tone === 'ok' ? 'g' : '';
  return `<span${cls ? ` class="${cls}"` : ''} data-strip-provider="${esc(label)}">${esc(label)}${flag}</span>`;
}

/** Per-provider compact `% left` chips from /api/v1/status (shared by the strip and Settings). */
function stripProviderParts(status) {
  const groups = shedAccountGroups(status);
  const parts = [];
  for (const g of groups) {
    if (!g.lead) continue;
    if (g.provider) parts.push(stripQuotaChip(g.short || g.lead.account, g.lead));
    else for (const a of g.signedIn) parts.push(stripQuotaChip(a.account, a));
  }
  if (!parts.length) {
    for (const g of groups) {
      if (g.signedOut.length) parts.push(stripQuotaChip(g.short || g.signedOut[0].account, g.signedOut[0]));
    }
  }
  return parts;
}

/** One-line host / heavy-slot / provider-quota strip from /api/v1/status; taps open Limits & Barn. Empty when nothing is reported. */
function hostStripHtml(status) {
  const hh = hostHealth(status);
  const heavy = heavySlots(status);
  const provParts = stripProviderParts(status);
  if (!hh && !heavy && !provParts.length) return '';
  const parts = [];
  if (hh?.name) parts.push(`<span data-strip-host>${esc(hh.name)}</span>`);
  if (hh?.backup?.tone === 'bad') parts.push(`<span class="r" data-strip-backup>backup ${esc(hh.backup.state || 'error')}</span>`);
  if (heavy) {
    const who = heavy.holders.map(holderLabel).filter(Boolean);
    parts.push(`<span class="${heavy.full ? 'a' : ''}" data-strip-heavy>heavy ${heavy.active}${heavy.max != null ? `/${heavy.max}` : ''}${who.length ? ` (${esc(who.join(', '))})` : ''}</span>`);
  }
  parts.push(...provParts);
  return `<button type="button" class="hoststrip" data-hoststrip aria-haspopup="dialog" aria-label="limits &amp; barn details"><span class="hs-line">${parts.join('<span class="m"> · </span>')}</span><i class="hs-go" aria-hidden="true">▸</i></button>`;
}

/** One segmented terminal quota bar showing remaining `% left`, with optional vertical linear-pace tick. */
function limitBarHtml(leftPct, pace, label) {
  const tone = quotaTone(leftPct);
  const tick = pace != null
    ? `<i class="lim-pace" style="left:${pace}%" data-lim-pace="${pace}" title="pace: ${pace}% left"></i>`
    : '';
  return `<div class="lim-track" role="progressbar" aria-valuenow="${leftPct}" aria-valuemin="0" aria-valuemax="100" aria-label="${esc(label)}"><div class="lim-fill ${tone}" style="width:${leftPct}%"></div>${tick}</div>`;
}

/** One signed-in account row inside a provider card: name, active/runs/warning badges, bar(s), reset countdown. */
function accountLimitsHtml(a, nowSec) {
  const badges = [
    a.active ? '<span class="lbl ok" data-acct-active>* active</span>' : '',
    a.runs > 0 ? `<span class="lim-runs" data-acct-runs>${a.runs} ${a.runs === 1 ? 'run' : 'runs'}</span>` : '',
    a.ending ? '<span class="lbl paused" data-acct-ending>ending</span>' : '',
    a.rateLimited ? '<span class="lbl bad" data-acct-limited>rate-limited</span>' : '',
  ].filter(Boolean).join(' ');
  const extraState = a.state && !/^(signed.?in|ok)$/i.test(a.state) ? a.state : '';
  const multi = a.windows.length > 1;
  let body = '';
  if (multi) {
    const winLefts = a.windows.map((w) => w.leftPct).filter((v) => v != null);
    const minLeft = winLefts.length ? Math.min(...winLefts) : null;
    const hasTighter = minLeft != null && winLefts.some((v) => v > minLeft);
    const rows = a.windows.map((w) => {
      const wid = w.id || 'quota';
      const wtone = w.leftPct != null ? quotaTone(w.leftPct) : 'm';
      const pace = paceLeftPct(w, nowSec);
      const reset = fmtResetIn(w.resetsAt, nowSec);
      const pctTxt = w.leftPct != null ? `${w.leftPct}% left` : 'n/a';
      const bindAttr = hasTighter && w.leftPct === minLeft ? ' data-lim-binding' : '';
      return `<div class="lim-win" data-lim-win="${esc(wid)}"${bindAttr}>` +
        `<div class="lim-wh"><span class="lim-wid">${esc(wid)}</span>` +
        `${reset ? `<span class="m" data-lim-reset>${esc(reset)}</span>` : ''}` +
        `<span class="lim-val${wtone ? ` ${wtone}` : ''}" data-win-left="${w.leftPct ?? ''}">${pctTxt}</span></div>` +
        `${w.leftPct != null ? limitBarHtml(w.leftPct, pace, `${a.account} ${wid} remaining`) : ''}</div>`;
    }).join('');
    body = `<div class="lim-wins" data-lim-wins>${rows}</div>` +
      `${extraState ? `<div class="lim-meta"><span>${esc(extraState)}</span></div>` : ''}`;
  } else {
    const w = a.windows[0] || null;
    const left = a.leftPct ?? w?.leftPct ?? null;
    const pace = w ? paceLeftPct(w, nowSec) : null;
    const reset = fmtResetIn(w?.resetsAt ?? a.resetsAt, nowSec);
    const winTag = w?.id && w.id.toLowerCase() !== 'quota' ? w.id : '';
    const meta = [
      winTag ? `<span>${esc(winTag)}</span>` : '',
      reset ? `<span data-lim-reset>${esc(reset)}</span>` : '',
      extraState ? `<span>${esc(extraState)}</span>` : '',
    ].filter(Boolean).join('<span class="m"> · </span>');
    body = `${left != null ? limitBarHtml(left, pace, `${a.account} remaining`) : ''}` +
      `${meta ? `<div class="lim-meta">${meta}</div>` : ''}`;
  }
  const headRight = !multi
    ? (a.leftPct != null
      ? `<span class="lim-val ${quotaTone(a.leftPct)}" data-acct-left="${a.leftPct}">${a.leftPct}% left</span>`
      : '<span class="lim-val m">n/a</span>')
    : '';
  return `<div class="lim-acct" data-acct="${esc(a.name)}">` +
    `<div class="lim-top"><span class="lim-id"><span class="lim-name">${esc(a.account)}</span>${badges ? ` ${badges}` : ''}</span>${headRight}</div>` +
    `${body}</div>`;
}

/** One T3-style terminal provider section: header + active summary, signed-in bars, collapsed signed-out rows. */
function providerCardHtml(g, nowSec) {
  const lead = g.lead;
  const summary = lead
    ? (lead.leftPct != null
      ? `<span class="lim-val ${quotaTone(lead.leftPct)}" data-lim-summary="${lead.leftPct}">${lead.leftPct}% left</span>`
      : `<span class="m">${esc(lead.state || 'signed in')}</span>`)
    : `<span class="m">${g.signedOut.length ? 'signed out' : g.active ? `${esc(g.active)} · no data` : 'no accounts'}</span>`;
  const signedInHtml = g.signedIn.map((a) => accountLimitsHtml(a, nowSec)).join('');
  const signedOutHtml = g.signedOut.length
    ? `<details class="lim-out" data-lim-signed-out><summary><span class="lim-tw">▸</span> signed out (${g.signedOut.length})</summary>` +
      `<div class="lim-out-list">${g.signedOut.map((a) => `<div class="lim-out-row" data-acct="${esc(a.name)}"><span>${esc(a.account)}</span><span class="lbl bad" data-acct-out>signed out</span></div>`).join('')}</div></details>`
    : '';
  return `<section class="lim-card" data-lim-provider="${esc(g.short || g.provider || 'other')}">` +
    `<div class="lim-h"><span class="lim-pt"><b>${esc(g.title)}</b>${lead ? ` <span class="m">· ${esc(lead.account)}</span>` : ''}</span>${summary}</div>` +
    `${signedInHtml || (!g.signedOut.length ? '<p class="m lim-empty">no usage reported</p>' : '')}` +
    `${signedOutHtml}</section>`;
}

/** The Limits & Barn sheet: T3-style provider quota cards, heavy-slot occupancy, and host / backup health. */
function hostSheetHtml(status, nowSec = Math.floor(Date.now() / 1000)) {
  const hh = hostHealth(status);
  const heavy = heavySlots(status);
  const groups = shedAccountGroups(status).filter((g) => g.accounts.length > 0 || g.active);
  const out = [];
  if (groups.length) {
    out.push(`<div class="lim-grid" data-sheet-limits>${groups.map((g) => providerCardHtml(g, nowSec)).join('')}</div>`);
  }
  if (heavy) {
    const n = heavy.max ?? Math.max(heavy.active, heavy.holders.length);
    const rows = Array.from({ length: n }, (_, i) => {
      const x = heavy.holders[i];
      const what = x ? `${esc(holderLabel(x))}${x.lane && x.repo ? ` <span class="m">· ${esc(x.lane)}</span>` : ''}` : i < heavy.active ? '<span class="m">in use</span>' : '<span class="m">free</span>';
      return `<div class="row" data-heavy-slot="${i + 1}"><div class="rm"><span class="rt">slot ${i + 1} · ${what}</span></div>
        <span class="tag ${x || i < heavy.active ? 'working' : ''}">${x || i < heavy.active ? 'held' : 'free'}</span></div>`;
    }).join('');
    out.push(`<p class="sh ${heavy.full ? 'a' : ''}">heavy slots ${heavy.active}${heavy.max != null ? `/${heavy.max}` : ''}</p>
      <div class="list" data-sheet-heavy>${rows || '<p class="m">no slots</p>'}</div>`);
  }
  if (hh) {
    const bk = hh.backup;
    out.push(`<p class="sh">host</p><div class="list" data-sheet-host>
      ${hh.name || hh.facts.length ? `<div class="row"><div class="rm"><span class="rt"><b>${esc(hh.name || 'host')}</b></span>
        ${hh.facts.length ? `<span class="rs wrap">${hh.facts.map(([k, v]) => `${esc(k)} ${esc(v)}`).join(' · ')}</span>` : ''}</div></div>` : ''}
      ${bk ? `<div class="row" data-backup="${esc(bk.tone || 'unknown')}"><div class="rm"><span class="rt"><b>backup</b></span>
        <span class="rs wrap">${esc([bk.state, bk.at ? `${relAge(bk.at)} ago` : '', bk.error].filter(Boolean).join(' · ') || 'reported')}</span></div>
        ${bk.state ? `<span class="tag ${bk.tone === 'ok' ? 'ok' : bk.tone === 'bad' ? 'warn' : ''}">${esc(bk.state)}</span>` : ''}</div>` : ''}
    </div>`);
  }
  return out.join('') || '<p class="m">drover reports no host, heavy-slot or account data</p>';
}

/** Taps on any host strip open the Limits & Barn sheet. */
function bindHostStrip() {
  document.querySelectorAll('[data-hoststrip]').forEach((b) => b.addEventListener('click', () => openHostSheet()));
}

const GAP_STATUS_CLASS = { open: 'bad', filed: 'paused', optional: '' };

/** Compact header badge for Setup / Gaps: hidden when unavailable, `0 gaps` when healthy, `setup · N gap(s)` when open. */
function setupBadgeHtml(setup) {
  if (!setup?.available) return '';
  if (setup.total === 0) {
    return '<button type="button" class="setup-btn ok" data-open-setup data-setup-count="0" aria-haspopup="dialog" aria-label="setup: 0 gaps"><span>0 gaps</span></button>';
  }
  const cls = setup.required > 0 ? ' warn' : '';
  const n = setup.total;
  const label = `${n} ${n === 1 ? 'gap' : 'gaps'}`;
  return `<button type="button" class="setup-btn${cls}" data-open-setup data-setup-count="${n}" aria-haspopup="dialog" aria-label="setup: ${esc(label)}"><span>setup · ${esc(label)}</span></button>`;
}

/** Inline summary for the Settings sheet's [setup] row. */
function setupSummaryHtml(setup) {
  if (!setup?.available) return '<span class="m" data-setup-unavailable>unavailable</span>';
  if (setup.total === 0) return '<span class="g" data-setup-count="0">0 gaps</span>';
  const n = setup.total;
  const parts = [`<span class="${setup.required ? 'a' : ''}" data-setup-count="${n}">${n} ${n === 1 ? 'gap' : 'gaps'}</span>`];
  if (setup.required && setup.optional) parts.push(`<span class="m">${setup.required} req · ${setup.optional} opt</span>`);
  else if (setup.toolCount) parts.push(`<span class="m">${setup.toolCount} tool</span>`);
  return parts.join('<span class="m"> · </span>');
}

/** One gap row inside a repo group: status pill, feature/tool badges, linked issue, gap description and fix hint. */
function setupGapRowHtml(g) {
  const stCls = GAP_STATUS_CLASS[g.status] || '';
  const badges = [
    `<span class="lbl${stCls ? ` ${stCls}` : ''}" data-gap-status="${esc(g.status)}">${esc(g.status)}</span>`,
    g.feature ? `<span class="lbl" data-gap-feature="${esc(g.feature)}">${esc(g.feature)}</span>` : '',
    g.scope === 'tool' ? `<span class="lbl stage s-p" data-gap-scope="tool">${esc(g.tool && g.tool !== g.feature ? `tool:${g.tool}` : 'tool')}</span>` : '',
  ].filter(Boolean).join(' ');
  let issHtml = '';
  let rowAttrs = '';
  if (g.issue?.number) {
    const issRepo = g.issue.repo || g.repo;
    const fullRef = `${issRepo}#${g.issue.number}`;
    const shortRef = issRepo && issRepo !== g.repo ? fullRef : `#${g.issue.number}`;
    const href = anvilLink('issues', issRepo, g.issue.number, g.issue.url);
    issHtml = href
      ? `<a class="lnk setup-iss" href="${esc(href)}" target="_blank" rel="noopener" data-gap-issue="${esc(fullRef)}">${esc(shortRef)}</a>`
      : `<span class="lbl setup-iss" data-gap-issue="${esc(fullRef)}">${esc(shortRef)}</span>`;
    rowAttrs = ` data-gap-open-repo="${esc(issRepo)}" data-gap-open-num="${g.issue.number}"`;
  }
  return `<div class="setup-row${rowAttrs ? ' tap' : ''}" data-gap-id="${esc(g.id)}"${rowAttrs}>` +
    `<div class="setup-top">${badges}${issHtml}</div>` +
    `<div class="setup-gap">${esc(g.gap)}</div>` +
    `${g.fix ? `<div class="setup-fix m">fix: ${esc(g.fix)}</div>` : ''}</div>`;
}

/** The Setup / Gaps sheet body: summary badge, 1-tap refresh, optional scope/required filters, and repo-grouped gaps. */
function setupSheetHtml(setup, { filter = 'all', busy = false } = {}) {
  const s = setup && typeof setup === 'object' ? setup : normalizeSetup(null);
  const age = s.scannedAt ? `${relAge(s.scannedAt)} ago` : '';
  const metaBits = [];
  if (!s.available) {
    metaBits.push('<span class="m">registry unavailable</span>');
  } else if (s.total === 0) {
    metaBits.push('<span class="lbl ok" data-setup-badge="ok">0 gaps</span>');
    if (s.scannedRepos) metaBits.push(`<span class="m">${s.scannedRepos} ${s.scannedRepos === 1 ? 'repo' : 'repos'}</span>`);
    if (age) metaBits.push(`<span class="m">scanned ${esc(age)}</span>`);
  } else {
    metaBits.push(`<span class="lbl${s.required ? ' paused' : ''}" data-setup-badge="gaps">${s.total} ${s.total === 1 ? 'gap' : 'gaps'}</span>`);
    const breakdown = [
      s.required ? `${s.required} req` : '',
      s.optional ? `${s.optional} opt` : '',
      s.toolCount ? `${s.toolCount} tool` : '',
    ].filter(Boolean).join(' · ');
    if (breakdown) metaBits.push(`<span class="m">${esc(breakdown)}</span>`);
    if (age) metaBits.push(`<span class="m">scanned ${esc(age)}</span>`);
  }
  const bar = `<div class="setup-bar"><div class="setup-meta">${metaBits.join('')}</div>` +
    `<button type="button" data-setup-refresh${busy ? ' aria-busy="true" disabled' : ''}><span>refresh</span></button></div>`;
  const showFilters = s.available && s.total > 0 && ((s.required > 0 && s.optional > 0) || s.toolCount > 0);
  const activeFilter = showFilters && (filter === 'required' && s.required > 0 || filter === 'tool' && s.toolCount > 0) ? filter : 'all';
  const chips = showFilters
    ? `<div class="chips setup-chips">` +
      `<button type="button" class="${activeFilter === 'all' ? 'on' : ''}" data-setup-filter="all"><span>all ${s.total}</span></button>` +
      `${s.required > 0 && s.optional > 0 ? `<button type="button" class="${activeFilter === 'required' ? 'on' : ''}" data-setup-filter="required"><span>required ${s.required}</span></button>` : ''}` +
      `${s.toolCount > 0 ? `<button type="button" class="${activeFilter === 'tool' ? 'on' : ''}" data-setup-filter="tool"><span>tool ${s.toolCount}</span></button>` : ''}` +
      `</div>`
    : '';
  let body = '';
  if (!s.available) {
    body = '<p class="m" data-setup-empty="unavailable">setup gap registry not reported by this drover build (GET /api/v1/setup)</p>';
  } else if (s.total === 0) {
    const scopeTxt = s.scannedRepos ? ` (${s.scannedRepos} ${s.scannedRepos === 1 ? 'repo' : 'repos'} scanned)` : '';
    body = `<div class="setup-ok" data-setup-empty="healthy"><span class="lbl ok">0 gaps</span><span class="m">all repos and tools ready${esc(scopeTxt)}</span></div>`;
  } else {
    const groups = filterSetupGroups(s, activeFilter);
    if (!groups.length) {
      body = '<p class="m" data-setup-empty="filtered">no gaps match this filter</p>';
    } else {
      body = `<div class="setup-grid" data-setup-groups>${groups.map((grp) => {
        const gAge = grp.scannedAt ? ` <span class="m">· ${esc(relAge(grp.scannedAt))} ago</span>` : '';
        const cnt = grp.gaps.length;
        const cntTxt = grp.required && grp.optional ? `${grp.required} req · ${grp.optional} opt` : `${cnt} ${cnt === 1 ? 'gap' : 'gaps'}`;
        return `<section class="setup-card" data-setup-repo="${esc(grp.repo)}">` +
          `<div class="setup-h"><span class="setup-rt"><b>${esc(grp.repo)}</b>${gAge}</span>` +
          `<span class="lbl${grp.required ? ' paused' : ''}" data-repo-gap-count="${cnt}">${esc(cntTxt)}</span></div>` +
          `${grp.gaps.map(setupGapRowHtml).join('')}</section>`;
      }).join('')}</div>`;
    }
  }
  return `<div data-setup-sheet>${bar}${chips}${body}</div>`;
}

/** Taps on any Setup / Gaps badge open the Setup / Gaps sheet. */
function bindSetupButtons() {
  document.querySelectorAll('[data-open-setup]').forEach((b) => b.addEventListener('click', () => openSetupSheet()));
}

/** Per-repo cap (effective vs configured), heavy flag and auto-recovery state. */
function repoCapsHtml(r) {
  const eff = r.effective_cap ?? r.configured_cap;
  const cap = eff !== r.configured_cap && r.configured_cap != null ? `cap ${eff}/${r.configured_cap}` : '';
  return [
    cap ? `<span class="lbl paused" data-cap>${esc(cap)}</span>` : '',
    r.heavy ? '<span class="lbl" data-repo-heavy>heavy</span>' : '',
    r.recovery_active ? '<span class="lbl paused" data-recovery="active">recovering</span>'
      : r.auto_recovery === false ? '<span class="lbl" data-recovery="off">auto-recovery off</span>' : '',
  ].filter(Boolean).join(' ');
}

function laneStateTone(st) {
  const s = String(st || '').toLowerCase();
  if (s === 'working' || s === 'running') return 'working';
  if (/fail|dead|error|crash/.test(s)) return 'bad';
  if (['blocked', 'needs', 'waiting-ask', 'waiting-approval', 'rate-limited'].includes(s)) return 'warn';
  return '';
}

const ROLE_TONES = {
  impl: 'g',
  fix: 'a',
  review: 'l',
  verify: 'l',
  design: 'c',
  architect: 'p',
  spike: 'p',
  job: 'c',
};

/** Structured lane role pill (`impl`, `fix`, `review`, `design`, `architect`, `spike`, `job`, …). */
function laneRoleBadge(role) {
  const r = normalizeLaneRole(role);
  if (!r) return '';
  const tone = ROLE_TONES[r] || '';
  return `<span class="lbl role${tone ? ` s-${tone}` : ''}" data-lane-role="${esc(r)}">${esc(r)}</span>`;
}

/** Stage + role pill(s) for lane metadata rows, deduplicating into a single pill when stage and role match. */
function laneStageRoleHtml(stage, role) {
  const s = String(stage || '').trim();
  const r = normalizeLaneRole(role);
  if (s && r && s === r) {
    const tone = ROLE_TONES[r] || STAGE_TONES[s] || 'g';
    return `<span class="lbl stage role s-${tone}" data-stage="${esc(s)}" data-lane-role="${esc(r)}">${esc(r)}</span>`;
  }
  return [stageBadge(s), laneRoleBadge(r)].filter(Boolean).join(' ');
}

/** Structured primary header for a `[lanes]` row: `repo · #issue` + title, `repo · job`, or fallback `name`. */
function laneHeadHtml(disp) {
  const tip = disp.rawName ? ` title="${esc(disp.rawName)}"` : '';
  if (disp.kind === 'issue') {
    const titleHtml = disp.title ? `<span class="lane-title" data-lane-title>${esc(disp.title)}</span>` : '';
    return `<span class="rt lane-head" data-lane-head="issue"${tip}><span class="lane-id"><b>${esc(disp.repo)}</b> <span class="m">·</span> <b>#${esc(disp.issue)}</b></span>${titleHtml}</span>`;
  }
  if (disp.kind === 'job') {
    return `<span class="rt lane-head" data-lane-head="job"${tip}><span class="lane-id"><b>${esc(disp.repo)}</b> <span class="m">·</span> <b>${esc(disp.job)}</b></span></span>`;
  }
  return `<span class="rt lane-head" data-lane-head="fallback"${tip}><span class="lane-id"><b>${esc(disp.rawName)}</b></span></span>`;
}

/** Compact lane telemetry badges for [lanes] rows: stage, role, provider/account, model, effort, tok/s, age, PR # (no raw cwd). */
function laneMetaHtml(lane, q = null, nowSec = Math.floor(Date.now() / 1000), disp = null) {
  const t = laneTelemetry(lane, q, nowSec);
  const d = disp || laneDisplay(lane, { q });
  const stage = d.kind === 'job' ? '' : (q?.stage || (['architect', 'design', 'verify'].includes(d.role) ? d.role : ''));
  const repo = d.repo || lane?.repo || '';
  const prHref = t.prNumber ? anvilLink('pulls', repo, t.prNumber, t.prUrl) : '';
  const prHtml = t.prNumber
    ? (prHref
      ? `<a class="lnk" href="${esc(prHref)}" target="_blank" rel="noopener" data-pr-link>PR #${t.prNumber}</a>`
      : `<span class="lbl" data-pr-link>PR #${t.prNumber}</span>`)
    : '';
  const parts = [
    laneStageRoleHtml(stage, d.role),
    t.providerAccount ? `<span class="lbl" data-lane-acct>${esc(t.providerAccount)}</span>` : '',
    t.model ? `<span class="lbl lane-model" data-lane-model title="${esc(t.model)}">${esc(t.model)}</span>` : '',
    t.effort ? `<span class="lbl" data-lane-effort>${esc(t.effort)}</span>` : '',
    t.tokS ? `<span class="lbl ok" data-lane-toks>${esc(t.tokS)}</span>` : '',
    t.age ? `<span class="lbl" data-lane-age>${esc(t.age)}</span>` : '',
    prHtml,
    t.exit != null && !t.live ? `<span class="lbl ${t.exit === 0 ? 'ok' : 'bad'}" data-lane-exit>exit ${t.exit}</span>` : '',
  ].filter(Boolean);
  return `<span class="rs wrap lane-meta">${parts.join(' ')}</span>`;
}

/** Lane detail drawer header: structured summary, raw Shed session ID, telemetry badges, issue/PR links, stop & kill controls. */
function laneSheetHeaderHtml(lane, q = null, nowSec = Math.floor(Date.now() / 1000)) {
  const t = laneTelemetry(lane, q, nowSec);
  const disp = laneDisplay(lane, {
    q,
    queue: state.queue,
    issues: state.issues,
    status: state.status,
    recentDone: state.recentDone,
  });
  const stage = disp.kind === 'job' ? '' : (q?.stage || (['architect', 'design', 'verify'].includes(disp.role) ? disp.role : ''));
  const repo = disp.repo || lane?.repo || '';
  const issueNum = disp.kind === 'issue' ? disp.issue : posInt(lane?.issue);
  const issueHref = repo && issueNum ? anvilLink('issues', repo, issueNum, q?.issue_url) : '';
  const prHref = t.prNumber ? anvilLink('pulls', repo, t.prNumber, t.prUrl) : '';
  const links = [
    issueHref ? `<a class="lnk" href="${esc(issueHref)}" target="_blank" rel="noopener" data-issue-link>${esc(repo)}#${esc(issueNum)}</a>`
      : (repo && issueNum ? `<span class="lbl">${esc(repo)}#${esc(issueNum)}</span>` : ''),
    t.prNumber ? (prHref
      ? `<a class="lnk" href="${esc(prHref)}" target="_blank" rel="noopener" data-pr-link>PR #${t.prNumber}</a>`
      : `<span class="lbl" data-pr-link>PR #${t.prNumber}</span>`) : '',
    t.branch ? `<span class="lbl" data-lane-branch title="${esc(t.branch)}">${esc(t.branch)}</span>` : '',
  ].filter(Boolean);
  const badges = [
    t.state ? `<span class="tag ${laneStateTone(t.state)}" data-lane-state>${esc(t.state)}</span>` : '',
    laneStageRoleHtml(stage, disp.role),
    t.providerAccount ? `<span class="lbl" data-lane-acct>${esc(t.providerAccount)}</span>` : '',
    t.model ? `<span class="lbl lane-model" data-lane-model title="${esc(t.model)}">${esc(t.model)}</span>` : '',
    t.effort ? `<span class="lbl" data-lane-effort>${esc(t.effort)}</span>` : '',
    t.tokS ? `<span class="lbl ok" data-lane-toks>${esc(t.tokS)}</span>` : '',
    t.age ? `<span class="lbl" data-lane-age>${esc(t.age)}</span>` : '',
    t.cpu ? `<span class="lbl" data-lane-cpu>${esc(t.cpu)}</span>` : '',
    t.rss ? `<span class="lbl" data-lane-rss>${esc(t.rss)}</span>` : '',
    t.exit != null && !t.live ? `<span class="lbl ${t.exit === 0 ? 'ok' : 'bad'}" data-lane-exit>exit ${t.exit}</span>` : '',
  ].filter(Boolean);
  const summaryHtml = disp.kind === 'issue'
    ? `<p class="lane-sheet-sum" data-lane-sheet-summary><b>${esc(disp.repo)}</b> <span class="m">·</span> <b>#${esc(disp.issue)}</b>${disp.title ? ` <span class="lane-sheet-title">${esc(disp.title)}</span>` : ''}</p>`
    : disp.kind === 'job'
      ? `<p class="lane-sheet-sum" data-lane-sheet-summary><b>${esc(disp.repo)}</b> <span class="m">·</span> <b>${esc(disp.job)}</b></p>`
      : '';
  const shedHtml = disp.rawName
    ? `<p class="lane-shed-row m">shed <code data-lane-shed>${esc(disp.rawName)}</code></p>`
    : '';
  return `
    <div class="lane-hdr" data-lane-hdr="${esc(lane?.name || '')}">
      ${summaryHtml}
      ${shedHtml}
      ${badges.length ? `<div class="lane-meta-row" data-lane-meta>${badges.join(' ')}</div>` : ''}
      ${links.length ? `<p class="lnks">${links.join(' ')}</p>` : ''}
      <div class="bar lane-ctl" data-lane-controls>
        ${t.live ? `
          <button id="lane-stop" type="button" data-lane-act="stop"><span>stop</span></button>
          <button id="lane-kill" type="button" class="bad" data-lane-act="kill"><span>kill</span></button>
        ` : ''}
        ${repo && issueNum ? `<button id="lane-issue" type="button"><span>issue #${issueNum}</span></button>` : ''}
        <button id="lane-refresh" type="button"><span>↻ tail</span></button>
      </div>
      ${t.live ? `
      <div class="msg r lane-confirm" id="lane-kill-confirm" data-lane-confirm hidden>
        <span>force kill <b>${esc(lane?.name || '')}</b>?</span>
        <span class="row-act">
          <button id="lane-kill-yes" type="button" class="bad"><span>confirm kill</span></button>
          <button id="lane-kill-no" type="button"><span>cancel</span></button>
        </span>
      </div>` : ''}
    </div>`;
}

/** Collapsible Queue `done · 24h (N)` section with configurable `24h` / `72h` / `7d` window pills and merged rows. */
function doneSectionHtml(doneItems = [], { hours = 24, expanded = false, nowSec = Math.floor(Date.now() / 1000) } = {}) {
  const h = normalizeDoneHours(hours);
  const label = doneWindowLabel(h);
  let inner = '';
  if (expanded) {
    const wins = DONE_WINDOWS.map((w) =>
      `<button type="button" class="${h === w ? 'on' : ''}" data-done-win="${w}"><span>${doneWindowLabel(w)}</span></button>`
    ).join('');
    const rows = doneItems.map((d) => {
      const prHref = d.pr_number ? anvilLink('pulls', d.repo, d.pr_number, d.pr_url) : '';
      const prHtml = d.pr_number
        ? (prHref
          ? `<a class="lnk" href="${esc(prHref)}" target="_blank" rel="noopener" data-pr-link>PR #${d.pr_number}</a>`
          : `<span class="lbl" data-pr-link>PR #${d.pr_number}</span>`)
        : '';
      const shaHtml = d.merge_sha
        ? `<span class="lbl" data-done-sha title="${esc(d.merge_sha)}">${esc(String(d.merge_sha).slice(0, 7))}</span>`
        : '';
      const age = fmtAge(d.merged_at, nowSec);
      return `
        <div class="row tap" data-done-repo="${esc(d.repo)}" data-done-num="${d.issue}">
          ${spriteIcon('merged', '✓')}
          <div class="rm">
            <span class="rt"><b>${esc(d.repo)}#${d.issue}</b> ${esc(d.title || `(issue #${d.issue})`)}</span>
            <span class="rs wrap">${prHtml} ${shaHtml}</span>
          </div>
          <span class="rv" data-done-age>${esc(age)}</span>
        </div>`;
    }).join('');
    inner = `
      <div class="chips done-wins" data-done-windows>${wins}</div>
      <div class="list" data-done-list>
        ${rows || `<p class="m" style="padding:8px 0">no merged issues in the last ${esc(label)}</p>`}
      </div>`;
  }
  return `<details class="done-sec" data-done-sec${expanded ? ' open' : ''}>` +
    `<summary class="done-sum" data-done-toggle><span class="done-tw">▸</span><span>done · ${esc(label)} (${doneItems.length})</span></summary>` +
    `${inner}</details>`;
}

/** Compact inline indicator pills (`draft N`, `outside M`) for a repo filter chip; empty when none. */
function repoPrChipHintHtml(counts) {
  const parts = prCountParts(counts);
  if (!parts.length) return '';
  return parts
    .map((p) => `<i class="chip-pr ${p.kind}" data-repo-${p.kind}="${p.count}">${esc(p.text)}</i>`)
    .join(' ');
}

/** Compact Queue header pill summarizing outside-agent & draft PRs in the current scope; empty when none. */
function queuePrHeaderPillHtml(items = []) {
  const counts = tallyExternalPrs(items);
  const parts = prCountParts(counts);
  if (!parts.length) return '';
  const inner = parts
    .map((p) => `<i class="chip-pr ${p.kind}" data-hdr-${p.kind}="${p.count}">${esc(p.text)}</i>`)
    .join(' ');
  return `<button type="button" class="ext-hdr-pill" data-ext-prs-jump title="outside-agent &amp; draft PRs"><span>${inner}</span></button>`;
}

/**
 * Collapsible Queue `outside / draft PRs` strip with PR #, title, branch, `draft` / `outside` tags,
 * Anvil link, and 1-tap `[mark ready]` + `[adopt]` actions. Gracefully hidden when `items` is empty.
 */
function externalPrsSectionHtml(items = [], { expanded = true, busy = null, nowSec = Math.floor(Date.now() / 1000) } = {}) {
  if (!Array.isArray(items) || !items.length) return '';
  const busySet = busy instanceof Set ? busy : new Set();
  const counts = tallyExternalPrs(items);
  const sumPills = prCountParts(counts)
    .map((p) => `<span class="lbl ${p.kind}">${esc(p.text)}</span>`)
    .join(' ');
  let inner = '';
  if (expanded) {
    const rows = items.map((p) => {
      const prNum = posInt(p.number);
      const issueNum = posInt(p.issue);
      const href = anvilLink('pulls', p.repo, prNum, p.url);
      const prLink = href
        ? `<a class="lnk" href="${esc(href)}" target="_blank" rel="noopener" data-ext-pr-link>PR #${prNum}</a>`
        : `<span class="lbl" data-ext-pr-link>PR #${prNum}</span>`;
      const tagHtml = [
        p.draft ? '<span class="lbl draft" data-ext-tag="draft">draft</span>' : '',
        p.external ? '<span class="lbl outside" data-ext-tag="outside">outside</span>' : '<span class="lbl queued" data-ext-tag="tracked">tracked</span>',
      ].filter(Boolean).join(' ');
      const brTitle = p.base_branch ? `${p.head_branch} → ${p.base_branch}` : p.head_branch;
      const branchHtml = p.head_branch
        ? `<span class="lbl ext-br" data-ext-branch title="${esc(brTitle)}">${esc(p.head_branch)}</span>`
        : '';
      const issueHtml = issueNum ? `<span class="lbl" data-ext-issue>#${issueNum}</span>` : '';
      const authorHtml = p.author ? `<span class="m" data-ext-author>${esc(p.author)}</span>` : '';
      const age = fmtAge(p.updated_at, nowSec);
      const ageHtml = age ? `<span class="m" data-ext-age>${esc(age)}</span>` : '';
      const readyKey = `ready:${p.repo}#${prNum}`;
      const adoptKey = `adopt:${p.repo}#${prNum}`;
      const readyBtn = p.draft
        ? `<button type="button" class="btn-ready" data-pr-ready-repo="${esc(p.repo)}" data-pr-ready-num="${prNum}"${busySet.has(readyKey) ? ' disabled aria-busy="true"' : ''}><span>mark ready</span></button>`
        : '';
      const adoptBtn = p.external && !p.tracked && issueNum
        ? `<button type="button" class="btn-adopt" data-pr-adopt-repo="${esc(p.repo)}" data-pr-adopt-num="${prNum}" data-pr-adopt-issue="${issueNum}"${busySet.has(adoptKey) ? ' disabled aria-busy="true"' : ''}><span>adopt</span></button>`
        : '';
      const acts = `${readyBtn}${adoptBtn}`;
      return `
        <div class="row ext-row" data-ext-pr-repo="${esc(p.repo)}" data-ext-pr-num="${prNum}">
          ${spriteIcon(p.draft ? 'needs' : 'rev', p.draft ? '~' : '+')}
          <div class="rm">
            <span class="rt"><b>${esc(p.repo)}</b> ${prLink} ${esc(p.title || `(PR #${prNum})`)}</span>
            <span class="rs wrap">${tagHtml} ${branchHtml} ${issueHtml} ${authorHtml} ${ageHtml}</span>
          </div>
          ${acts ? `<span class="row-act">${acts}</span>` : ''}
        </div>`;
    }).join('');
    inner = `<div class="list ext-list" data-ext-prs-list>${rows}</div>`;
  }
  return `<details class="ext-sec" data-ext-prs-sec${expanded ? ' open' : ''}>` +
    `<summary class="ext-sum" data-ext-prs-toggle><span class="ext-tw">▸</span><span>outside / draft PRs (${items.length})</span>${sumPills ? ` ${sumPills}` : ''}</summary>` +
    `${inner}</details>`;
}

/** Issue detail sheet verdict & failure history card. */
function verdictsHtml(verdicts = [], q = null, nowSec = Math.floor(Date.now() / 1000)) {
  const conflict = q?.workflow?.update_conflict;
  const conflictHtml = conflict
    ? `<div class="msg a" data-update-conflict><b>update conflict</b>${Array.isArray(conflict.files) && conflict.files.length ? `: ${esc(conflict.files.join(', '))}` : ''}</div>`
    : '';
  if (!verdicts.length) return conflictHtml;
  const [latest, ...rest] = verdicts;
  const tone = latest.fail ? 'r' : latest.pass ? 'g' : '';
  const metaBits = [
    latest.sha ? `@${latest.sha.slice(0, 7)}` : '',
    latest.pr ? `PR #${latest.pr}` : '',
    latest.ts ? `${fmtAge(latest.ts, nowSec)} ago` : '',
  ].filter(Boolean);
  const histHtml = rest.length
    ? `<details class="verd-hist" data-verdict-history><summary>previous verdicts (${rest.length})</summary>` +
      rest.map((v) => {
        const badge = v.fail ? '<span class="lbl bad">FAIL</span>' : v.pass ? '<span class="lbl ok">PASS</span>' : '<span class="lbl">review</span>';
        const mb = [v.sha ? `@${v.sha.slice(0, 7)}` : '', v.ts ? `${fmtAge(v.ts, nowSec)} ago` : ''].filter(Boolean).join(' · ');
        return `<div class="verd-prev"><p class="m">${badge}${mb ? ` ${esc(mb)}` : ''}</p><div class="body-md">${esc(v.body)}</div></div>`;
      }).join('') + `</details>`
    : '';
  return `${conflictHtml}
    <div class="verd" data-verdicts>
      <p class="sh ${tone}">verdict · ${latest.fail ? 'FAIL' : latest.pass ? 'PASS' : 'review'}${verdicts.length > 1 ? ` (${verdicts.length})` : ''}</p>
      ${metaBits.length ? `<p class="m" data-verdict-meta>${esc(metaBits.join(' · '))}</p>` : ''}
      <div class="body-md verd-body${latest.fail ? ' bad' : ''}" data-last-verdict>${esc(latest.body)}</div>
      ${histHtml}
    </div>`;
}

/** Unqueued repo issues rendered inside the [backlog] sheet with 1-tap [+ queue]. */
function backlogListHtml(items = [], repo = '', nowSec = Math.floor(Date.now() / 1000)) {
  if (!items.length) {
    return `<p class="m" style="padding:12px 0">no unqueued open issues in ${esc(repo)}</p>`;
  }
  return `<div class="list" data-backlog-list>${items.map((it) => {
    const num = Number(it.number);
    const labels = (it.labels || []).slice(0, 3).map((l) => `<span class="lbl">${esc(l)}</span>`).join(' ');
    const age = fmtAge(it.created_at, nowSec);
    return `
      <div class="row tap" data-backlog-item="${num}">
        <div class="rm">
          <span class="rt"><b>#${num}</b> ${esc(it.title)}</span>
          <span class="rs wrap">${labels}${age ? ` <span class="m">${esc(age)}</span>` : ''}</span>
        </div>
        <span class="row-act">
          <button type="button" data-backlog-queue="${num}"><span>+ queue</span></button>
        </span>
      </div>`;
  }).join('')}</div>`;
}

function renderScene() {
  updateScene({
    pack: state.pack,
    theme: state.themeJson,
    repos: state.status?.repos || [],
    lanes: state.lanes,
    queue: state.queue,
    asks: state.status?.open_asks || [],
    issues: state.issues,
    onLane: (name) => openLaneTail(name),
    renderAsks: (host, asks) => renderAskCards(host, splitAsks(asks).open),
    onIssue: (repo, num) => {
      const it = state.issues.find((x) => x.repo === repo && x.number === num);
      if (it) openIssueSheet(it);
    },
  });
  setSceneOpen(state.sceneOpen);
}

function sparkSvg(values, { tight = false } = {}) {
  const arr = Array.isArray(values) && values.length ? values.map((v) => Number(v) || 0) : [0, 0, 0, 0, 0, 0, 0];
  const lo = tight ? Math.min(...arr) : Math.min(0, ...arr);
  const hi = Math.max(...arr);
  const span = hi - lo;
  const w = 100, h = 18;
  const pts = arr.map((v, i) => {
    const x = arr.length === 1 ? w : (i / (arr.length - 1)) * w;
    const norm = span > 0 ? (v - lo) / span : (tight && hi !== 0 ? 0.5 : 0);
    const y = h - 2 - norm * (h - 4);
    return `${x.toFixed(1)},${y.toFixed(1)}`;
  });
  const area = `0,${h} ${pts.join(' ')} ${w},${h}`;
  return `<svg class="spark" viewBox="0 0 ${w} ${h}" preserveAspectRatio="none">
    <polygon class="spark-fill" points="${area}"></polygon>
    <polyline points="${pts.join(' ')}"></polyline>
  </svg>`;
}

// 1-based scheduling rank of each waiting queue item ("repo#issue" -> n), in
// `position` order; scoped to one repo when `repo` is set. Search never renumbers.
function queueRanks(queue, repo = '') {
  const pos = (q) => (Number.isFinite(Number(q.position)) && q.position !== null && q.position !== '' ? Number(q.position) : Infinity);
  const ranks = new Map();
  queue
    .map((q, i) => ({ q, i }))
    .filter(({ q }) => isActiveQueueItem(q) && !IN_PROGRESS_STAGES.includes(q.stage || 'queued') && (!repo || q.repo === repo))
    .sort((a, b) => (pos(a.q) - pos(b.q)) || (a.i - b.i))
    .forEach(({ q }, k) => ranks.set(`${q.repo}#${q.issue}`, k + 1));
  return ranks;
}

function renderQueue() {
  const repos = state.status?.repos || [];
  const stats = state.stats || {
    merged_7d: 0, merged_daily: [0,0,0,0,0,0,0], done_today: 0, busy: 0,
    approval: 0, owner: 0, rate_limited: 0, rounds_per_issue: 1.0,
    in_flight: 0, in_flight_cap: 0, needs_you: 0, in_progress: 0, queued: 0,
  };
  const pausedRepos = repos.filter((r) => r.paused);
  const pausedReposCount = pausedRepos.length;
  const activeReposCount = repos.length - pausedReposCount;

  const issueByKey = new Map();
  const openCountByRepo = new Map();
  for (const it of state.issues) {
    issueByKey.set(`${it.repo}#${it.number}`, it);
    openCountByRepo.set(it.repo, (openCountByRepo.get(it.repo) || 0) + 1);
  }
  const activeQueue = activeQueueItems(state.queue);
  const queuedKeys = queuedKeySet(state.queue);
  const queueCountByRepo = new Map();
  for (const q of activeQueue) {
    queueCountByRepo.set(q.repo, (queueCountByRepo.get(q.repo) || 0) + 1);
  }
  const repoByName = new Map(repos.map((r) => [r.name, r]));

  const qLower = state.search.trim().toLowerCase();
  const matchesSearch = (repo, number, title, labels, extra = '') => {
    if (!qLower) return true;
    const hay = `${repo}#${number} ${title || ''} ${(labels || []).join(' ')} ${extra}`.toLowerCase();
    return hay.includes(qLower);
  };

  const ranks = queueRanks(activeQueue, state.repoFilter);
  // Enriched active queue items (preserving queue order; merged/closed live in `done`)
  const enrichedQueue = activeQueue
    .filter((q) => !state.repoFilter || q.repo === state.repoFilter)
    .map((q) => {
      const iss = issueByKey.get(`${q.repo}#${q.issue}`);
      const rinfo = repoByName.get(q.repo);
      return {
        repo: q.repo,
        number: q.issue,
        title: iss?.title || q.title || `(issue #${q.issue})`,
        body: iss?.body || '',
        state: iss?.state || 'open',
        labels: iss?.labels || [],
        paused: rinfo ? rinfo.paused : Boolean(iss?.paused),
        queued: true,
        stage: q.stage || 'queued',
        pr_number: q.pr_number,
        pr_url: q.pr_url,
        pr_draft: isPrDraft(q, state.status),
        head_sha: q.head_sha,
        last_verdict: q.last_verdict,
        round: q.round,
        q,
        ...blockedInfo(q.waiting, q.blocked_by, q.issue),
        position: q.position,
        rank: ranks.get(`${q.repo}#${q.issue}`) || 0,
      };
    })
    .filter((it) => matchesSearch(it.repo, it.number, it.title, it.labels, `${it.stage} ${it.waiting} ${blockedText(it.blocked)} ${it.pr_draft ? 'draft' : ''}`));

  const inProgressItems = enrichedQueue.filter((i) => IN_PROGRESS_STAGES.includes(i.stage));
  const queuedOnlyItems = enrichedQueue
    .filter((i) => !IN_PROGRESS_STAGES.includes(i.stage))
    .sort((a, b) => a.rank - b.rank);

  const backlogItems = state.issues.filter((it) => {
    if (it.queued || queuedKeys.has(queueKey(it.repo, it.number))) return false;
    if (state.repoFilter && it.repo !== state.repoFilter) return false;
    return matchesSearch(it.repo, it.number, it.title, it.labels);
  });
  const shownBacklog = backlogItems.slice(0, state.issueLimit);

  const epics = epicProgress([...state.issues, ...(state.closedIssues || [])], state.queue);
  const grouping = state.epicGroup && epics.size > 0;

  const shownRows = [];
  const issueRowHtml = (it, cls = '') => {
    const spKey = it.stage === 'impl' || it.stage === 'fix' ? 'impl'
      : ['review', 'verify', 'architect', 'design'].includes(it.stage) ? 'rev'
      : it.stage === 'waiting-ask' ? 'needs'
      : 'queued';
    const labels = (it.labels || []).filter((l) => !cls || !epicOf([l])).slice(0, 3).map((l) => `<span class="lbl">${esc(l)}</span>`).join(' ');
    const stageTag = it.queued
      ? `${stageBadge(it.stage || 'queued')} ${roundTag(it.q)} ${prInlineHtml(it.q)}`
      : (it.paused ? `<span class="lbl paused">paused</span>` : '');
    const waitTag = it.waiting ? `<span class="lbl paused">${esc(it.waiting)}</span>` : '';
    const blockTag = blockedHtml(it.blocked || []);
    const di = shownRows.push(it) - 1;
    return `
      <div class="row tap${cls ? ` ${cls}` : ''}" data-issue-repo="${esc(it.repo)}" data-issue-num="${it.number}" data-mo-key="${esc(queueKey(it.repo, it.number))}" data-dag-i="${di}">
        ${it.rank ? `<span class="qn" title="queue position">${it.rank}</span>` : ''}
        ${spriteIcon(spKey, it.queued ? '>' : '#')}
        <div class="rm">
          <span class="rt"><b>${esc(it.repo)}#${it.number}</b> ${esc(it.title)}</span>
          <span class="rs wrap">${stageTag} ${waitTag} ${blockTag} ${labels}</span>
        </div>
        ${it.queued ? '' : '<span class="rv">open</span>'}
      </div>`;
  };

  // Rows of one section; with grouping on, epic members nest under a collapsible header and keep their rank.
  const rowsHtml = (rows) => {
    if (!grouping) return rows.map((it) => issueRowHtml(it)).join('');
    return epicSegments(rows).map((seg) => {
      if (!seg.epic) return issueRowHtml(seg.rows[0]);
      const open = !state.epicCollapsed.has(seg.epic);
      const p = epics.get(seg.epic) || { merged: 0, total: seg.rows.length };
      return `
      <button type="button" class="eh" data-epic="${esc(seg.epic)}" aria-expanded="${open}">
        <span class="ec">${open ? '▾' : '▸'}</span><span><b>epic:${esc(seg.epic)}</b> <span class="m">· ${p.merged}/${p.total} merged</span></span>
      </button>${open ? seg.rows.map((it) => issueRowHtml(it, 'in1')).join('') : ''}`;
    }).join('');
  };

  const pausedRepoRows = pausedRepos
    .filter((r) => !qLower || `${r.name} ${r.provider} ${r.integration}`.toLowerCase().includes(qLower))
    .map((r) => `
      <div class="row tap" data-paused-repo="${esc(r.name)}">
        ${spriteIcon('idle', '||')}
        <div class="rm">
          <span class="rt"><b>${esc(r.name)}</b> <span class="m">(${esc(r.integration)})</span></span>
          <span class="rs">${openCountByRepo.get(r.name) || 0} open · ${r.queued} queued · cap ${r.configured_cap}</span>
        </div>
        <span class="row-act">
          <button type="button" class="btn-resume" data-toggle-pause="${esc(r.name)}" data-next-paused="false"><span>resume</span></button>
        </span>
      </div>`).join('');

  const prCountsByRepo = repoPrCounts(state.status, state.queue);
  const scopedExternalPrs = collectExternalAndDraftPrs({
    status: state.status,
    queue: state.queue,
    issues: state.issues,
    repoFilter: state.repoFilter,
  });
  const externalPrs = state.search
    ? collectExternalAndDraftPrs({
      status: state.status,
      queue: state.queue,
      issues: state.issues,
      repoFilter: state.repoFilter,
      search: state.search,
    })
    : scopedExternalPrs;
  const extPrsExpanded = state.extPrsExpanded !== false;
  const extPrsHtml = externalPrsSectionHtml(externalPrs, {
    expanded: extPrsExpanded,
    busy: state.prActionBusy,
  });

  const activeRepos = repos.filter((r) => !r.paused);
  const selectedRepoObj = state.repoFilter ? repoByName.get(state.repoFilter) : null;
  const activeRepoChips = activeRepos.map((r) => {
    const isOn = state.repoFilter === r.name && state.queueFilter !== 'paused';
    const queueN = queueCountByRepo.get(r.name) || 0;
    const prHint = repoPrChipHintHtml(prCountsByRepo.get(r.name));
    return `<button type="button" class="${isOn ? 'on' : ''}" data-active-repo="${esc(r.name)}"><span>● ${esc(r.name)} ${r.in_flight}/${r.configured_cap} · ${queueN}${prHint ? ` ${prHint}` : ''}</span></button>`;
  }).join('');

  const doneHours = normalizeDoneHours(state.doneHours);
  const doneExpanded = Boolean(state.doneExpanded);
  const doneItems = recentDoneItems({
    recentDone: state.recentDone,
    status: state.status,
    queue: state.queue,
    events: state.doneEvents?.length ? [...(state.events || []), ...state.doneEvents] : state.events,
    repoFilter: state.repoFilter,
    search: state.search,
    hours: doneHours,
  });
  const doneHtml = doneSectionHtml(doneItems, { hours: doneHours, expanded: doneExpanded });

  let bodySections = '';
  if (state.queueFilter === 'paused') {
    bodySections = `
      <p class="sh">paused repos (${pausedReposCount} of ${repos.length})</p>
      <div class="list">
        ${pausedRepoRows || '<p class="m" style="padding:12px 0">no paused repos</p>'}
      </div>`;
  } else if (state.queueFilter === 'queued') {
    bodySections = `
      ${extPrsHtml}
      ${inProgressItems.length ? `<p class="sh g">in progress (${inProgressItems.length})</p><div class="list">${rowsHtml(inProgressItems)}</div>` : ''}
      <p class="sh">queued (${queuedOnlyItems.length}${state.repoFilter ? ` in ${esc(state.repoFilter)}` : ''})</p>
      <div class="list">
        ${queuedOnlyItems.length ? rowsHtml(queuedOnlyItems) : '<p class="m" style="padding:12px 0">no queued issues</p>'}
      </div>
      ${doneHtml}`;
  } else {
    bodySections = `
      ${extPrsHtml}
      ${inProgressItems.length ? `<p class="sh g">in progress (${inProgressItems.length})</p><div class="list">${rowsHtml(inProgressItems)}</div>` : ''}
      ${queuedOnlyItems.length ? `<p class="sh">queued (${queuedOnlyItems.length})</p><div class="list">${rowsHtml(queuedOnlyItems)}</div>` : ''}
      ${doneHtml}
      <p class="sh">open issues (${backlogItems.length}${state.repoFilter ? ` in ${esc(state.repoFilter)}` : ''}${activeReposCount === 0 && pausedReposCount > 0 ? ' · all fleets paused' : ''})</p>
      <div class="list">
        ${shownBacklog.length ? rowsHtml(shownBacklog) : '<p class="m" style="padding:12px 0">no matching issues</p>'}
      </div>
      ${backlogItems.length > shownBacklog.length
        ? `<div class="pager"><button id="btn-more-issues" type="button"><span>show more (${backlogItems.length - shownBacklog.length} remaining)</span></button></div>`
        : ''}`;
  }

  const dag = state.queueFilter === 'paused' ? dagLayout([]) : dagLayout(shownRows);
  const dagOn = dagShown(state.dagMode, state.repoFilter, dag);
  state.dag = dagOn ? dag : null;

  $('#main').innerHTML = `
    <div class="tabh">
      <span class="tw"><b>the paddock</b> <span class="m">· queue</span></span>
      ${queuePrHeaderPillHtml(scopedExternalPrs)}
      ${setupBadgeHtml(state.setup)}
      <button id="btn-fleets" type="button"><span>fleets…</span></button>
      <button id="btn-drive" type="button"><span>drive now</span></button>
    </div>

    ${hostStripHtml(state.status)}

    <div class="chips">
      <button type="button" class="${state.queueFilter === 'all' && !state.repoFilter ? 'on' : ''}" data-qf="all"><span>all ${state.issues.length}</span></button>
      <button type="button" class="${state.queueFilter === 'queued' ? 'on' : ''}" data-qf="queued"><span>queued ${activeQueue.length}</span></button>
      ${activeRepoChips}
      <button type="button" class="${state.queueFilter === 'paused' ? 'on' : ''}" data-qf="paused"><span>paused ${pausedReposCount}</span></button>
      ${epics.size && state.queueFilter !== 'paused' ? `<button type="button" class="${state.epicGroup ? 'on' : ''}" data-epic-toggle><span>epics</span></button>` : ''}
      ${dag.edges.length ? `<button type="button" class="${dagOn ? 'on' : ''}" data-dag-toggle><span>graph</span></button>` : ''}
      ${state.repoFilter && selectedRepoObj?.paused ? `<button type="button" class="on" id="btn-clear-repo"><span>repo:${esc(state.repoFilter)} ×</span></button>` : ''}
      ${selectedRepoObj ? `<button type="button" class="${selectedRepoObj.paused ? 'btn-resume' : 'btn-pause'}" data-toggle-pause="${esc(selectedRepoObj.name)}" data-next-paused="${selectedRepoObj.paused ? 'false' : 'true'}"><span>${selectedRepoObj.paused ? `resume ${esc(selectedRepoObj.name)}` : `pause ${esc(selectedRepoObj.name)}`}</span></button>` : ''}
    </div>

    <div class="stats">
      <div class="st"><b>${stats.merged_7d}</b><span class="m">merged · 7d</span>${sparkSvg(stats.merged_daily)}</div>
      <div class="st"><b>${stats.busy}</b><span class="m">busy</span></div>
      <div class="st ${stats.approval ? 'warn' : ''}"><b>${stats.approval}</b><span class="m">approval</span></div>
      <div class="st ${stats.owner ? 'warn' : ''}"><b>${stats.owner}</b><span class="m">owner</span></div>
      <div class="st ${stats.rate_limited ? 'warn' : ''}"><b>${stats.rate_limited}</b><span class="m">rate-limited</span></div>
      <div class="st"><b>${Number(stats.rounds_per_issue || 1).toFixed(1)}</b><span class="m">rounds / issue</span></div>
      <div class="st"><b>${stats.in_flight}/${stats.in_flight_cap}</b><span class="m">in flight</span></div>
      <div class="st"><b>${state.issues.length}</b><span class="m">open issues</span></div>
    </div>

    <div class="stats">
      <div class="st ${stats.needs_you ? 'warn' : ''}"><b>${stats.needs_you}</b><span class="m">needs you</span></div>
      <div class="st"><b>${stats.in_progress}</b><span class="m">in progress</span></div>
      <div class="st"><b>${stats.queued}</b><span class="m">queued</span></div>
      <div class="st"><b>${stats.done_today}</b><span class="m">done today</span></div>
    </div>

    <div class="filter-bar">
      <input id="issue-search" type="search" value="${esc(state.search)}" placeholder="${state.queueFilter === 'paused' ? 'filter paused repos…' : `filter ${state.queueFilter === 'queued' ? activeQueue.length + ' queued' : state.issues.length + ' open'} issues (repo, #num, title, label)…`}">
      <button id="btn-backlog" type="button" data-open-backlog><span>backlog${state.repoFilter ? ` · ${esc(state.repoFilter)}` : ''}</span></button>
      <button id="btn-new-issue" type="button"><span>+ new issue</span></button>
    </div>

    <div class="dag-host${dagOn ? ' dag-on' : ''}" data-dag-host>${bodySections}</div>
  `;

  $('#btn-fleets').addEventListener('click', openFleetsSheet);
  $('#btn-drive').addEventListener('click', () => triggerDrive(state.repoFilter || null));
  bindHostStrip();
  bindSetupButtons();
  $('#btn-backlog')?.addEventListener('click', () => openBacklogSheet(state.repoFilter || ''));
  $('#btn-new-issue').addEventListener('click', openNewIssueSheet);
  $('#btn-clear-repo')?.addEventListener('click', () => { state.repoFilter = ''; state.issueLimit = 80; renderQueue(); });
  $('#btn-more-issues')?.addEventListener('click', () => { state.issueLimit += 100; renderQueue(); });

  const main = $('#main');
  main.querySelectorAll('[data-ext-prs-jump]').forEach((b) => {
    b.addEventListener('click', () => {
      if (state.queueFilter === 'paused') state.queueFilter = 'all';
      if (state.extPrsExpanded === false) {
        state.extPrsExpanded = true;
        localStorage.setItem('drover.ext-prs-expanded', '1');
        renderQueue();
      }
      document.querySelector('#main [data-ext-prs-sec]')?.scrollIntoView?.({ block: 'nearest' });
    });
  });

  main.querySelectorAll('[data-ext-prs-sec]').forEach((el) => {
    el.addEventListener('toggle', () => {
      const next = Boolean(el.open);
      if (next === (state.extPrsExpanded !== false)) return;
      state.extPrsExpanded = next;
      localStorage.setItem('drover.ext-prs-expanded', next ? '1' : '0');
      renderQueue();
    });
  });

  main.querySelectorAll('[data-pr-ready-repo]').forEach((b) => {
    b.addEventListener('click', (e) => {
      e.stopPropagation();
      markPrReady(b.dataset.prReadyRepo, Number(b.dataset.prReadyNum));
    });
  });

  main.querySelectorAll('[data-pr-adopt-repo]').forEach((b) => {
    b.addEventListener('click', (e) => {
      e.stopPropagation();
      adoptExternalPr(
        b.dataset.prAdoptRepo,
        Number(b.dataset.prAdoptNum),
        b.dataset.prAdoptIssue ? Number(b.dataset.prAdoptIssue) : null,
      );
    });
  });

  document.querySelectorAll('[data-qf]').forEach((b) => {
    b.addEventListener('click', () => {
      state.queueFilter = b.dataset.qf;
      if (state.queueFilter === 'all' || state.queueFilter === 'paused') {
        state.repoFilter = '';
      }
      state.issueLimit = 80;
      renderQueue();
    });
  });

  document.querySelectorAll('[data-active-repo]').forEach((b) => {
    b.addEventListener('click', () => {
      const rname = b.dataset.activeRepo;
      if (state.repoFilter === rname && state.queueFilter !== 'paused') {
        state.repoFilter = '';
      } else {
        state.repoFilter = rname;
        if (state.queueFilter === 'paused') state.queueFilter = 'all';
      }
      state.issueLimit = 80;
      renderQueue();
    });
  });

  bindPauseButtons($('#main'));

  document.querySelectorAll('[data-epic-toggle]').forEach((b) => {
    b.addEventListener('click', () => {
      state.epicGroup = !state.epicGroup;
      localStorage.setItem('drover.epic-group', state.epicGroup ? '1' : '0');
      renderQueue();
    });
  });

  document.querySelectorAll('[data-dag-toggle]').forEach((b) => {
    b.addEventListener('click', () => {
      state.dagMode = dagOn ? '0' : '1';
      localStorage.setItem('drover.dag', state.dagMode);
      renderQueue();
    });
  });

  document.querySelectorAll('[data-epic]').forEach((h) => {
    h.addEventListener('click', () => {
      const slug = h.dataset.epic;
      if (state.epicCollapsed.has(slug)) state.epicCollapsed.delete(slug);
      else state.epicCollapsed.add(slug);
      saveEpicCollapsed();
      renderQueue();
    });
  });

  document.querySelectorAll('[data-done-sec]').forEach((el) => {
    el.addEventListener('toggle', () => {
      if (Boolean(el.open) === Boolean(state.doneExpanded)) return;
      state.doneExpanded = Boolean(el.open);
      localStorage.setItem('drover.done-expanded', state.doneExpanded ? '1' : '0');
      renderQueue();
    });
  });

  document.querySelectorAll('[data-done-win]').forEach((b) => {
    b.addEventListener('click', () => {
      const h = normalizeDoneHours(b.dataset.doneWin);
      state.doneHours = h;
      localStorage.setItem('drover.done-hours', String(h));
      renderQueue();
      refreshDone(h);
    });
  });

  document.querySelectorAll('[data-done-repo]').forEach((row) => {
    row.addEventListener('click', (e) => {
      if (e.target instanceof Element && e.target.closest('a[href]')) return;
      const repo = row.dataset.doneRepo;
      const num = Number(row.dataset.doneNum);
      const d = doneItems.find((x) => x.repo === repo && x.issue === num);
      const iss = issueByKey.get(`${repo}#${num}`) || (state.closedIssues || []).find((x) => x.repo === repo && x.number === num);
      openIssueSheet({
        repo,
        number: num,
        title: iss?.title || d?.title || `(issue #${num})`,
        body: iss?.body || '',
        state: iss?.state || 'closed',
        labels: iss?.labels || [],
        url: iss?.url || d?.issue_url || '',
        pr_number: d?.pr_number,
        pr_url: d?.pr_url,
        merge_sha: d?.merge_sha,
        merged_at: d?.merged_at,
        stage: 'merged',
      });
    });
  });

  document.querySelectorAll('[data-paused-repo]').forEach((row) => {
    row.addEventListener('click', () => {
      state.repoFilter = row.dataset.pausedRepo;
      state.queueFilter = 'all';
      renderQueue();
    });
  });

  const inp = $('#issue-search');
  inp.addEventListener('input', () => {
    const pos = inp.selectionStart;
    state.search = inp.value;
    state.issueLimit = 80;
    renderQueue();
    const again = $('#issue-search');
    if (again) { again.focus(); again.setSelectionRange(pos, pos); }
  });

  document.querySelectorAll('[data-issue-repo]').forEach((row) => {
    row.addEventListener('click', (e) => {
      if (e.target instanceof Element && e.target.closest('a[href]')) return;
      const repo = row.dataset.issueRepo;
      const num = Number(row.dataset.issueNum);
      const it = issueByKey.get(`${repo}#${num}`) || enrichedQueue.find((x) => x.repo === repo && x.number === num);
      if (it) openIssueSheet(it);
    });
  });

  bindDag();
  applyMoments();
}

let dagObserver = null;

/** Draws the rail for state.dag on the right of the rows, against their measured centres (rows vary in height). */
function drawDag() {
  const host = $('[data-dag-host]');
  if (!host || typeof host.getBoundingClientRect !== 'function') return;
  host.querySelector('svg.dag')?.remove();
  const lay = state.dag;
  if (!lay) { host.style.removeProperty('--dag-w'); return; }
  const g = dagGeom(host.clientWidth);
  host.style.setProperty('--dag-w', `${dagWidth(lay.tracks, g)}px`);
  const top = host.getBoundingClientRect().top;
  const ys = [];
  host.querySelectorAll('[data-dag-i]').forEach((el) => {
    const b = el.getBoundingClientRect();
    ys[Number(el.dataset.dagI)] = b.top - top + b.height / 2;
  });
  host.insertAdjacentHTML('afterbegin', dagSvg(lay, ys, host.scrollHeight, g));
  if (state.dagFocus) dagFocus(host, dagRow(host, state.dagFocus));
}

/** The rail row with this queue key, if shown. */
function dagRow(host, key) {
  return [...host.querySelectorAll('[data-dag-i]')].find((el) => el.dataset.moKey === key) || null;
}

/** Clears rail focus: every row and edge back to its resting state. */
function dagUnfocus(host) {
  host.classList.remove('dag-hl');
  host.querySelectorAll('.dag-me, .dag-up, .dag-down, .dag .hl').forEach((el) => el.classList.remove('dag-me', 'dag-up', 'dag-down', 'hl'));
}

/** Focuses one row: brightens only its direct blockers and dependents (rows and edges), dims the rest. */
function dagFocus(host, row) {
  dagUnfocus(host);
  if (!row || !state.dag) return;
  const i = Number(row.dataset.dagI);
  const { up, down } = dagNeighbors(state.dag, i);
  if (!up.length && !down.length) return;
  host.classList.add('dag-hl');
  row.classList.add('dag-me');
  for (const [list, cls] of [[up, 'dag-up'], [down, 'dag-down']]) {
    for (const j of list) host.querySelector(`[data-dag-i="${j}"]`)?.classList.add(cls);
  }
  host.querySelectorAll(`.dag [data-dag-from="${i}"], .dag [data-dag-to="${i}"], .dag [data-dag-node="${i}"]`).forEach((el) => el.classList.add('hl'));
  for (const j of [...up, ...down]) host.querySelector(`.dag [data-dag-node="${j}"]`)?.classList.add('hl');
}

/**
 * Rail drawing, redraw on resize, and focus: hovering a row highlights its direct blockers and dependents; a tap
 * (touch has no hover) keeps that row focused until another row is tapped.
 */
function bindDag() {
  dagObserver?.disconnect();
  dagObserver = null;
  const host = $('[data-dag-host]');
  if (!host || typeof host.addEventListener !== 'function') return;
  if (!state.dag) state.dagFocus = '';
  drawDag();
  if (!state.dag) return;
  if (typeof ResizeObserver === 'function') {
    dagObserver = new ResizeObserver(() => drawDag());
    dagObserver.observe(host);
  }
  const rowOf = (e) => (e.target instanceof Element ? e.target.closest('[data-dag-i]') : null);
  host.addEventListener('pointerover', (e) => {
    if (e.pointerType === 'touch') return;
    const row = rowOf(e);
    if (row && !row.classList.contains('dag-me')) dagFocus(host, row);
  });
  host.addEventListener('pointerdown', (e) => {
    const row = rowOf(e);
    state.dagFocus = row?.dataset.moKey || '';
    dagFocus(host, row);
  });
  host.addEventListener('pointerleave', (e) => {
    if (e.pointerType === 'touch') return;
    const kept = state.dagFocus && dagRow(host, state.dagFocus);
    if (kept) dagFocus(host, kept); else dagUnfocus(host);
  });
}

function queueEntry(repo, issue) {
  return pickQueueEntry(state.queue, repo, issue);
}

function isFirstInRepo(repo, issue) {
  return repoOrder(state.queue, repo)[0] === Number(issue);
}

/** Runs one queue action against drover's REST API, then refreshes. Resolves true on success. */
async function queueAction(act, repo, issue, extra = {}) {
  const base = `/api/v1/queue/${encodeURIComponent(repo)}`;
  const ref = `${repo}#${issue}`;
  try {
    if (act === 'top') {
      await api(`${base}/reorder`, { method: 'POST', body: JSON.stringify({ order: toTopOrder(state.queue, repo, issue), actor: 'ui' }) });
      showToast(`moved ${ref} to top`, 'g');
    } else if (act === 'park' || act === 'unpark') {
      await api(`${base}/${Number(issue)}/park`, { method: 'POST', body: JSON.stringify({ parked: act === 'park', actor: 'ui' }) });
      showToast(`${act}ed ${ref}`, 'g');
    } else if (act === 'blockers') {
      const blockers = extra.blockers || [];
      await api(`${base}/${Number(issue)}/blockers`, { method: 'POST', body: JSON.stringify({ blockers, actor: 'ui' }) });
      showToast(blockers.length ? `${ref} blocked by ${blockers.map((n) => `#${n}`).join(' ')}` : `cleared blockers on ${ref}`, 'g');
    } else if (act === 'remove') {
      await api(`${base}/${Number(issue)}`, { method: 'DELETE' });
      showToast(`removed ${ref}`, 'g');
    } else {
      return false;
    }
    refresh(true);
    return true;
  } catch (e) {
    showToast(`${act} failed: ${e.message}`, 'r');
    return false;
  }
}

/** Marks a draft PR ready for review via `POST /api/v1/repos/{repo}/pulls/{pr}/ready`. */
async function markPrReady(repo, prNum) {
  const num = posInt(prNum);
  const r = String(repo || '').trim();
  if (!r || !num) return false;
  const busy = state.prActionBusy || (state.prActionBusy = new Set());
  const key = `ready:${r}#${num}`;
  if (busy.has(key)) return false;
  busy.add(key);
  if (state.tab === 'queue') renderQueue();
  try {
    await api(markPrReadyPath(r, num), { method: 'POST', body: JSON.stringify({ actor: 'ui' }) });
    showToast(`marked ${r} PR #${num} ready`, 'g');
    refresh(true);
    return true;
  } catch (e) {
    showToast(`mark ready failed: ${e.message}`, 'r');
    return false;
  } finally {
    busy.delete(key);
    if (state.tab === 'queue') renderQueue();
  }
}

/** Adopts an outside-agent PR into Drover's queue via `from_pr` (`POST /api/v1/queue`). */
async function adoptExternalPr(repo, prNum, issueNum = null) {
  const num = posInt(prNum);
  const r = String(repo || '').trim();
  if (!r || !num) return false;
  const busy = state.prActionBusy || (state.prActionBusy = new Set());
  const key = `adopt:${r}#${num}`;
  if (busy.has(key)) return false;
  busy.add(key);
  if (state.tab === 'queue') renderQueue();
  const body = adoptPrPayload({ repo: r, number: num, issue: issueNum });
  try {
    await api('/api/v1/queue', { method: 'POST', body: JSON.stringify(body) });
    showToast(body.issue ? `adopted ${r}#${body.issue} (PR #${num})` : `adopted ${r} PR #${num}`, 'g');
    refresh(true);
    return true;
  } catch (e) {
    showToast(`adopt failed: ${e.message}`, 'r');
    return false;
  } finally {
    busy.delete(key);
    if (state.tab === 'queue') renderQueue();
  }
}

function classifyEvent(ev) {
  const k = String(ev.kind || '');
  if (k === 'merged') return 'merges';
  if (k === 'verdict') return 'verdicts';
  if (k.includes('ask') || k === 'needs-decision') return 'asks';
  if (k.includes('spawn') || k.includes('lane') || k === 'run-done') return 'lanes';
  return 'other';
}

function isImportant(ev) {
  const c = classifyEvent(ev);
  return c === 'merges' || c === 'asks' || (c === 'verdicts' && String(ev.data?.body || '').startsWith('FAIL'));
}

function eventSummary(ev) {
  const k = String(ev.kind || '');
  const d = ev.data || {};
  const issueRef = ev.issue != null ? `${ev.repo}#${ev.issue}` : ev.repo;
  const titleText = typeof d.title === 'string' && d.title ? ` ${d.title}` : '';
  if (k === 'merged') {
    const pr = d.pr || d.pr_number ? ` · PR #${d.pr || d.pr_number}` : '';
    return {
      sprite: 'merged',
      ascii: '✓',
      title: `merged into ${d.into || d.integration || 'staging'}${pr}`,
      sub: `${issueRef}${titleText}`,
    };
  }
  if (k === 'verdict') {
    const body = String(d.body || '');
    const pass = body.startsWith('PASS');
    const fail = body.startsWith('FAIL');
    return {
      sprite: fail ? 'fail' : 'rev',
      ascii: fail ? '!' : '≡',
      title: fail ? 'verdict · FAIL' : pass ? 'verdict · PASS' : 'verdict',
      sub: `${issueRef}${titleText}`,
      tone: fail ? 'bad' : '',
    };
  }
  if (k === 'checks-pass' || k === 'checks-fail') {
    const g = parseGates(d.tail);
    const fail = k === 'checks-fail';
    const counts = g.total ? ` · ${g.passed}/${g.total - g.skipped}` : '';
    return {
      sprite: fail ? 'fail' : 'done',
      ascii: fail ? '!' : '✓',
      title: `checks · ${fail ? 'FAIL' : 'pass'}${counts}${d.pr ? ` · PR #${d.pr}` : ''}`,
      sub: `${issueRef}${g.failedNames.length ? ` · ${g.failedNames.join(', ')}` : ''}`,
      tone: fail ? 'bad' : '',
    };
  }
  if (k === 'ask-opened' || k === 'needs-decision') {
    return {
      sprite: 'needs',
      ascii: '?',
      title: `ask · ${d.kind || 'owner'}`,
      sub: `${issueRef} ${trunc(d.question || d.title || '', 110)}`,
      tone: 'warn',
    };
  }
  if (k === 'ask-answered') {
    return {
      sprite: 'done',
      ascii: '✓',
      title: `ask answered · ${ev.actor}`,
      sub: `${issueRef} ${trunc(d.answer || '', 100)}`,
    };
  }
  if (k === 'spawn-started' || k === 'lane-spawned') {
    return {
      sprite: d.role === 'rev' ? 'rev' : 'impl',
      ascii: '>',
      title: `spawned ${d.role || 'lane'}${d.agent ? ` · ${d.agent}` : ''}`,
      sub: `${issueRef}${titleText}`,
    };
  }
  if (k === 'run-done') {
    return {
      sprite: 'done',
      ascii: '·',
      title: `lane done · ${d.agent || ev.actor}`,
      sub: `${issueRef}${titleText}`,
    };
  }
  if (k === 'mirror-pushed' || k === 'mirror-failed') {
    const u = String(d.remote_url || '');
    const host = u.includes('github.com') ? 'github'
      : u.includes('gitlab.com') ? 'gitlab'
      : u.includes('azure.com') ? 'azure'
      : u;
    const br = d.branch ? ` (${d.branch})` : '';
    const sha = d.sha ? ` · ${String(d.sha).slice(0, 7)}` : '';
    const err = d.error ? ` · ${trunc(d.error, 80)}` : '';
    return {
      sprite: k === 'mirror-failed' ? 'fail' : 'done',
      ascii: k === 'mirror-failed' ? '!' : '↑',
      title: `${k === 'mirror-failed' ? 'mirror failed' : 'mirrored'} · ${host}${br}${sha}`,
      sub: `${issueRef}${err}`,
      tone: k === 'mirror-failed' ? 'bad' : '',
    };
  }
  if (k === 'setup-scanned') {
    const n = Array.isArray(d.gaps) ? d.gaps.length : 0;
    return {
      sprite: n ? 'needs' : 'done',
      ascii: n ? '!' : '✓',
      title: `setup scan · ${n} ${n === 1 ? 'gap' : 'gaps'}`,
      sub: `${issueRef}${n ? ` · ${trunc(d.gaps.map((g) => g?.id || g?.gap).filter(Boolean).join(', '), 90)}` : ''}`,
      tone: n ? 'warn' : '',
    };
  }
  if (k === 'gap-closed') {
    return {
      sprite: 'done',
      ascii: '✓',
      title: `gap closed${d.item ? ` · ${trunc(d.item, 60)}` : ''}`,
      sub: `${issueRef}${d.sha ? ` · @${String(d.sha).slice(0, 7)}` : ''}`,
    };
  }
  return {
    sprite: 'queued',
    ascii: '·',
    title: `${k}${ev.actor ? ` · ${ev.actor}` : ''}`,
    sub: `${issueRef}${titleText}`,
  };
}

/** The logbook for the current filter + repo, restarted from the live window when either changes. */
function logbook() {
  const key = `${state.eventFilter}|${state.repoFilter}`;
  if (state.log.key !== key) state.log = { key, events: state.events.slice(), done: false, busy: false, limit: 0 };
  return state.log;
}

/** One page further back: `before_seq` + `kind` when drover honours them, else a wider newest-first window. */
async function loadOlderEvents() {
  const log = logbook();
  if (log.busy || log.done) return;
  log.busy = true;
  log.stalled = false;
  const label = $('#ev-more span');
  if (label) label.textContent = 'loading…';
  const repo = state.repoFilter;
  const caps = state.eventCaps;
  const kindsFor = () => (caps.kind === false ? null : EVENT_KINDS[state.eventFilter] || null);
  const learn = (page, opts) => {
    const h = pageHonours(page, opts);
    if (opts.kinds && (!h.kind || page.length)) caps.kind = h.kind;
    if (opts.before != null && (!h.before || page.length)) caps.before = h.before;
    return h;
  };
  let kinds = kindsFor();
  try {
    if (caps.before !== false) {
      const before = oldestSeq(log.events);
      const page = before == null ? [] : await api(eventsUrl({ repo, kinds, before }));
      const list = Array.isArray(page) ? page : [];
      if (learn(list, { before, kinds }).before) {
        log.events = mergeEvents(log.events, list);
        if (list.length < EVENT_PAGE) log.done = true;
      }
      kinds = kindsFor();
    }
    if (caps.before === false && !log.done) {
      const limit = Math.min(EVENT_LIMIT_MAX, (log.limit || BOARD_EVENTS) + EVENT_PAGE);
      const page = await api(eventsUrl({ repo, kinds, limit }));
      const list = Array.isArray(page) ? page : [];
      learn(list, { kinds });
      const had = log.events.length;
      log.events = mergeEvents(log.events, list);
      log.limit = limit;
      if (log.events.length === had || list.length < limit || limit >= EVENT_LIMIT_MAX) log.done = true;
    }
  } catch (e) {
    // A drover that rejects `kind=` outright gets client-side filtering from here on.
    if (kinds) caps.kind = false;
    else {
      log.stalled = true; // the button retries; scrolling doesn't, so a dead server isn't hammered
      showToast(`older events failed: ${e.message}`, 'r');
    }
  } finally {
    log.busy = false;
    if (state.tab === 'events' && state.log === log) renderEvents();
  }
}

let olderObs = null;
function watchOlder(btn) {
  olderObs?.disconnect();
  olderObs = null;
  if (!btn || typeof IntersectionObserver !== 'function') return;
  olderObs = new IntersectionObserver((ents) => { if (ents.some((x) => x.isIntersecting)) loadOlderEvents(); }, { rootMargin: '0px 0px 400px 0px' });
  olderObs.observe(btn);
}

function renderEvents() {
  const filters = ['all', 'merges', 'verdicts', 'lanes', 'asks', 'important'];
  const log = logbook();
  const filtered = log.events.filter((ev) => {
    if (state.repoFilter && ev.repo !== state.repoFilter) return false;
    if (state.eventFilter === 'all') return true;
    if (state.eventFilter === 'important') return isImportant(ev);
    return classifyEvent(ev) === state.eventFilter;
  });

  const groups = new Map();
  for (const ev of filtered) {
    const b = dayBucket(ev.ts);
    if (!groups.has(b)) groups.set(b, []);
    groups.get(b).push(ev);
  }

  let sectionsHtml = '';
  for (const [bucket, evs] of groups.entries()) {
    sectionsHtml += `<p class="sh">${esc(bucket)}</p><div class="list">`;
    sectionsHtml += evs.map((ev) => {
      const s = eventSummary(ev);
      return `
        <div class="row tap" data-ev-seq="${ev.seq}">
          ${spriteIcon(s.sprite, s.ascii)}
          <div class="rm">
            <span class="rt">${esc(s.title)}</span>
            <span class="rs ${s.tone || ''}">${esc(s.sub)}</span>
          </div>
          <span class="rv">${esc(relAge(ev.ts))}</span>
        </div>`;
    }).join('');
    sectionsHtml += '</div>';
  }

  $('#main').innerHTML = `
    <div class="tabh">
      <span class="tw"><b>logbook</b> <span class="m">· events</span></span>
      ${state.repoFilter ? `<button type="button" id="ev-clear-repo"><span>repo:${esc(state.repoFilter)} ×</span></button>` : ''}
    </div>
    <div class="chips">
      ${filters.map((f) => `<button type="button" class="${state.eventFilter === f ? 'on' : ''}" data-ef="${f}"><span>${f}</span></button>`).join('')}
    </div>
    ${sectionsHtml || (log.done ? '<p class="m" style="padding:12px 0">no events match this filter</p>' : '')}
    ${log.done
      ? (sectionsHtml ? '<p class="m" style="padding:12px 0">· start of log ·</p>' : '')
      : `<div class="pager"><button id="ev-more" type="button"><span>${log.busy ? 'loading…' : 'load older events'}</span></button></div>`}
  `;

  $('#ev-more')?.addEventListener('click', loadOlderEvents);
  watchOlder(log.done || log.stalled ? null : $('#ev-more'));
  $('#ev-clear-repo')?.addEventListener('click', () => { state.repoFilter = ''; renderEvents(); });
  document.querySelectorAll('[data-ef]').forEach((b) => {
    b.addEventListener('click', () => { state.eventFilter = b.dataset.ef; renderEvents(); });
  });
  document.querySelectorAll('[data-ev-seq]').forEach((row) => {
    row.addEventListener('click', () => {
      const seq = Number(row.dataset.evSeq);
      const ev = log.events.find((x) => x.seq === seq);
      if (ev) openEventSheet(ev);
    });
  });
}

const LIVE_LANE_STATES = ['starting', 'running', 'working', 'idle', 'asleep'];
const NEEDS_LANE_STATES = ['blocked', 'needs', 'waiting-ask'];
const GATE_ROLES = ['rev', 'review', 'verify', 'check', 'checking', 'gate'];
const GATE_STAGES = ['checking', 'verify', 'review', 'ready-to-merge'];
const LANE_GROUPS = [
  ['needs', 'needs you / blocked', 'r'],
  ['working', 'working', 'g'],
  ['gate', 'at the gate', ''],
  ['recent', 'recent / done', ''],
];

// Which board section a lane belongs in, from its own state/role plus the
// queue stage and open asks of the issue it works on.
function laneGroup(lane, q, asked) {
  const st = String(lane.state || '');
  if (NEEDS_LANE_STATES.includes(st)) return 'needs';
  if (!LIVE_LANE_STATES.includes(st)) return 'recent';
  const stage = String(q?.stage || '');
  if (asked || stage === 'waiting-ask' || String(q?.waiting || '').startsWith('blocked')) return 'needs';
  if (GATE_ROLES.includes(String(lane.role || '')) || GATE_STAGES.includes(stage)) return 'gate';
  return 'working';
}

function groupLanes(lanes, queue = [], asks = []) {
  const qByKey = queueMapByKey(queue);
  const asked = new Set(asks.map((a) => `${a.repo}#${a.issue}`));
  const groups = { needs: [], working: [], gate: [], recent: [] };
  for (const l of lanes) {
    const key = `${l.repo}#${l.issue}`;
    const q = qByKey.get(key);
    groups[laneGroup(l, q, asked.has(key))].push({ ...l, stage: q?.stage || '' });
  }
  return groups;
}

function renderLanes() {
  const repos = state.status?.repos || [];
  const countsByRepo = new Map();
  for (const it of state.issues) {
    countsByRepo.set(it.repo, (countsByRepo.get(it.repo) || 0) + 1);
  }
  const groups = groupLanes(state.lanes, state.queue, state.status?.open_asks || []);
  const activeN = groups.needs.length + groups.working.length + groups.gate.length;

  const qByKey = queueMapByKey(state.queue);
  const titlesByKey = new Map();
  const addTitle = (repo, num, title) => {
    const r = String(repo || '').trim();
    const n = posInt(num);
    const t = String(title || '').trim();
    if (r && n && t && !titlesByKey.has(queueKey(r, n))) titlesByKey.set(queueKey(r, n), t);
  };
  for (const it of state.issues || []) addTitle(it?.repo, it?.number ?? it?.issue, it?.title);
  for (const it of state.closedIssues || []) addTitle(it?.repo, it?.number ?? it?.issue, it?.title);
  for (const it of state.recentDone || []) addTitle(it?.repo, it?.issue ?? it?.number, it?.title);
  for (const it of state.status?.recent_done || []) addTitle(it?.repo, it?.issue ?? it?.number, it?.title);
  for (const it of state.status?.queue || []) addTitle(it?.repo, it?.issue ?? it?.number, it?.title);
  for (const it of state.status?.issues || []) addTitle(it?.repo, it?.number ?? it?.issue, it?.title);

  const laneRow = (l) => {
    const q = l.repo && posInt(l.issue) > 0 ? (qByKey.get(queueKey(l.repo, l.issue)) || null) : null;
    const disp = laneDisplay(l, { q, titlesByKey, queue: state.queue });
    const qEff = q || (disp.kind === 'issue' ? (qByKey.get(queueKey(disp.repo, disp.issue)) || null) : null);
    const tip = l.name ? ` title="${esc(l.name)}"` : '';
    const moKey = `${esc(`lane:${l.name}`)}${disp.kind === 'issue' ? ` ${esc(queueKey(disp.repo, disp.issue))}` : ''}`;
    const spriteRole = ['rev', 'review', 'verify', 'architect', 'design'].includes(disp.role || l.role) ? 'rev' : 'impl';
    return `
    <div class="row tap" data-lane-name="${esc(l.name)}"${tip} data-mo-key="${moKey}">
      ${spriteIcon(spriteRole, '>')}
      <div class="rm">
        ${laneHeadHtml(disp)}
        ${laneMetaHtml(l, qEff, undefined, disp)}
      </div>
      <span class="tag ${laneStateTone(l.state)}">${esc(l.state)}</span>
    </div>`;
  };

  const repoRow = (r) => {
    const openN = countsByRepo.get(r.name) || 0;
    return `
      <div class="row tap" data-repo-jump="${esc(r.name)}">
        ${spriteIcon(r.paused ? 'idle' : 'queued', r.paused ? '||' : '●')}
        <div class="rm">
          <span class="rt"><b>${esc(r.name)}</b> <span class="m">(${esc(r.provider)} · ${esc(r.integration)})</span></span>
          <span class="rs wrap">${openN} open · ${r.in_flight}/${r.effective_cap ?? r.configured_cap} in flight · ${r.queued} queued ${repoCapsHtml(r)}</span>
        </div>
        <span class="row-act">
          <span class="tag ${r.paused ? 'warn' : 'ok'}">${r.paused ? 'paused' : 'active'}</span>
          <button type="button" class="${r.paused ? 'btn-resume' : 'btn-pause'}" data-toggle-pause="${esc(r.name)}" data-next-paused="${r.paused ? 'false' : 'true'}"><span>${r.paused ? 'resume' : 'pause'}</span></button>
        </span>
      </div>`;
  };

  const activeRepos = repos.filter((r) => !r.paused);
  const pausedRepos = repos.filter((r) => r.paused);

  $('#main').innerHTML = `
    <div class="tabh">
      <span class="tw"><b>lanes</b> <span class="m">· shed</span></span>
      ${setupBadgeHtml(state.setup)}
      <button id="btn-drive-lanes" type="button"><span>drive now</span></button>
    </div>
    ${hostStripHtml(state.status)}

    ${activeN ? '' : '<p class="m" style="padding:8px 0">no active lanes running in shed</p>'}
    ${LANE_GROUPS.map(([key, label, tone]) => {
      const ls = groups[key];
      if (!ls.length) return '';
      const shown = key === 'recent' ? ls.slice(0, 15) : ls;
      return `<p class="sh ${tone}">${label} (${ls.length})</p><div class="list" data-lane-group="${key}">${shown.map(laneRow).join('')}</div>`;
    }).join('')}

    ${activeRepos.length ? `<p class="sh g">active repos (${activeRepos.length})</p><div class="list">${activeRepos.map(repoRow).join('')}</div>` : ''}

    <button id="btn-toggle-repos" type="button" class="sh-toggle" aria-expanded="${String(state.reposExpanded)}">
      <span>${state.reposExpanded ? '▾' : '▸'} paused repos (${pausedRepos.length} of ${repos.length})</span>
      <span>${state.reposExpanded ? 'hide' : 'show'}</span>
    </button>
    ${state.reposExpanded ? `<div class="list">${pausedRepos.map(repoRow).join('')}</div>` : ''}
  `;

  $('#btn-drive-lanes').addEventListener('click', () => triggerDrive(null));
  bindHostStrip();
  bindSetupButtons();
  $('#btn-toggle-repos').addEventListener('click', () => {
    state.reposExpanded = !state.reposExpanded;
    localStorage.setItem('drover.repos-expanded', state.reposExpanded ? '1' : '0');
    renderLanes();
  });
  bindPauseButtons($('#main'));
  document.querySelectorAll('[data-lane-name]').forEach((row) => {
    row.addEventListener('click', (e) => {
      if (e.target instanceof Element && e.target.closest('a[href]')) return;
      openLaneTail(row.dataset.laneName);
    });
  });
  applyMoments();
  document.querySelectorAll('[data-repo-jump]').forEach((row) => {
    row.addEventListener('click', () => {
      state.repoFilter = row.dataset.repoJump;
      state.queueFilter = 'all';
      state.tab = 'queue';
      location.hash = 'queue';
      localStorage.setItem('drover.tab', 'queue');
      renderAll();
    });
  });
}

function jobDotTone(status) {
  if (status === 'running') return 'run';
  if (status === 'ok') return 'ok';
  if (status === 'error') return 'bad';
  if (status === 'skipped') return 'skip';
  return 'never';
}

function jobViewModel(job, { lanes = null, runningKeys = null, nowSec = Math.floor(Date.now() / 1000) } = {}) {
  const eff = effectiveJobStatus(job, lanes, runningKeys);
  return {
    eff,
    toneTag: jobToneTag(job),
    cadence: fmtCadence(job.interval_secs),
    timing: jobTiming(job, nowSec, eff.isRunning),
    openIss: jobOpenIssue(job),
    metrics: Array.isArray(job.metrics) ? job.metrics : [],
  };
}

function jobRowHtml(job, opts = {}) {
  const { eff, toneTag, cadence, timing, openIss, metrics } = jobViewModel(job, opts);
  const metricChips = metrics.map((m) => {
    const t = metricTrend(m);
    return `<span class="jmet ${t.tone}">${esc(t.label)}</span>`;
  });
  if (!metricChips.length && (eff.status === 'skipped' || job.skip_reason)) {
    const reason = String(job.skip_reason || 'skipped').replace(/^skip:\s*/i, '');
    metricChips.push(`<span class="jmet m">skip: ${esc(reason)}</span>`);
  }
  const nextHtml = timing.due ? `<span class="jdue">${esc(timing.nextText)}</span>` : esc(timing.nextText);
  const issueHtml = openIss
    ? `<button type="button" class="job-iss" data-job-issue-repo="${esc(job.repo)}" data-job-issue-num="${openIss.number}" title="${esc(openIss.title || `open issue #${openIss.number}`)}">#${openIss.number}</button>`
    : '';
  const busyRun = eff.isRunning;
  return `
    <div class="row tap job-row${eff.isRunning ? ' is-running' : ''}${job.enabled === false ? ' is-disabled' : ''}"
      data-job-repo-row="${esc(job.repo)}"
      data-job-name="${esc(job.job)}"
      ${eff.activeLane ? `data-job-lane="${esc(eff.activeLane)}"` : ''}>
      <i class="jdot ${jobDotTone(eff.status)}" title="${esc(eff.status)}" aria-hidden="true">●</i>
      <div class="rm">
        <span class="rt job-head">
          <b>${esc(job.job)}</b>
          ${toneTag ? `<span class="lbl ${toneTag.cls}">${esc(toneTag.text)}</span>` : ''}
          ${cadence ? `<span class="jcad">${esc(cadence)}</span>` : ''}
          <span class="lbl jst-${esc(eff.status)}">${esc(eff.status)}</span>
          ${issueHtml}
        </span>
        <span class="rs job-meta">${esc(timing.lastText)} · ${nextHtml}${metricChips.length ? ` · ${metricChips.join(' · ')}` : ''}</span>
      </div>
      <span class="row-act">
        <button type="button" class="job-run" data-job-run-repo="${esc(job.repo)}" data-job-run-name="${esc(job.job)}"${busyRun ? ' aria-busy="true" disabled' : ''}><span>${busyRun ? 'running' : 'run'}</span></button>
      </span>
    </div>`;
}

function jobSheetHtml(job, opts = {}) {
  const { events = [], nowSec = Math.floor(Date.now() / 1000) } = opts;
  const { eff, toneTag, cadence, timing, openIss, metrics } = jobViewModel(job, { ...opts, nowSec });
  const hist = Array.isArray(job.metric_history) ? job.metric_history : (Array.isArray(job.history) ? job.history : []);
  const recentEvs = jobEventsFor(events, job.repo, job.job).slice(0, 5);
  const evTail = recentEvs.map((ev) => ev.data?.tail || ev.data?.output || ev.data?.body || ev.data?.detail || '').find(Boolean) || '';
  const tail = String(job.last_tail || job.last_output || job.tail || evTail || '');
  const lastAt = job.last_run_at ? `${timing.lastText} (${new Date(Number(job.last_run_at) * 1000).toLocaleString()})` : 'never run';
  const nextAt = timing.due
    ? 'due now'
    : (job.next_run_at && !eff.isRunning && job.enabled !== false && !job.repo_paused
      ? `${timing.nextText} (${new Date(Number(job.next_run_at) * 1000).toLocaleString()})`
      : timing.nextText);

  const metricsHtml = metrics.length ? `
    <p class="sh">ratchet metrics (${metrics.length})</p>
    <div class="list">
      ${metrics.map((m) => {
        const t = metricTrend(m);
        const samples = Array.isArray(m.history) ? m.history.map((x) => (typeof x === 'object' ? Number(x?.value) : Number(x))).filter(Number.isFinite) : [];
        const betterNote = m.better ? ` · ${esc(m.better)} is better` : '';
        const prevNote = t.prevText ? `prev ${esc(t.prevText)}` : 'initial baseline';
        return `
          <div class="jmet-row">
            <div><b>${esc(t.name)}</b> <span class="m">(${prevNote}${betterNote})</span></div>
            <div class="jmet-val ${t.tone}">${esc(t.valText)}${t.state === 'slipped' ? ' slipped' : ''}${t.arrow ? ` ${t.arrow}` : ''}</div>
            ${samples.length >= 2 ? `<div style="flex-basis:100%">${sparkSvg(samples, { tight: true })}</div>` : ''}
          </div>`;
      }).join('')}
    </div>` : '';

  const historyHtml = hist.length ? `
    <p class="sh">metric history (${hist.length})</p>
    <div class="list">
      ${hist.slice(0, 10).map((h) => {
        const when = fmtAge(h.ts || h.at, nowSec);
        const vals = Array.isArray(h.metrics)
          ? h.metrics.map((m) => metricTrend(m).label).join(' · ')
          : (h.value != null ? fmtMetricValue(h.value, h.unit) : String(h.summary || h.status || ''));
        return `<div class="jmet-row"><span class="m">${esc(when || 'run')}</span><span class="jmet-val">${esc(vals)}</span></div>`;
      }).join('')}
    </div>` : '';

  const recentEvsHtml = recentEvs.length ? `
    <p class="sh">recent runs (${recentEvs.length})</p>
    <div class="list">
      ${recentEvs.map((ev) => {
        const st = String(ev.data?.status || ev.kind || '');
        const detail = String(ev.data?.summary || ev.data?.detail || '');
        return `
          <div class="jmet-row">
            <span><b>${esc(st)}</b>${detail ? ` <span class="m">${esc(trunc(detail, 72))}</span>` : ''}</span>
            <span class="m">${esc(fmtAge(ev.ts, nowSec))}</span>
          </div>`;
      }).join('')}
    </div>` : '';

  return `<div data-job-sheet data-job-sheet-repo="${esc(job.repo)}" data-job-sheet-name="${esc(job.job)}">
    <div class="job-head" style="margin-bottom:var(--s2)">
      ${toneTag ? `<span class="lbl ${toneTag.cls}">${esc(toneTag.text)}</span>` : ''}
      ${cadence ? `<span class="lbl">every ${esc(cadence)}</span>` : ''}
      <span class="lbl jst-${esc(eff.status)}">${esc(eff.status)}</span>
      ${job.enabled === false ? '<span class="lbl paused">disabled</span>' : ''}
      ${job.repo_paused ? '<span class="lbl paused">repo paused</span>' : ''}
    </div>
    <p class="m">last: ${esc(lastAt)}</p>
    <p class="m">next: ${esc(nextAt)}</p>
    <div class="bar">
      <button type="button" data-sheet-job-run="${esc(job.repo)}" data-sheet-job-name="${esc(job.job)}"${eff.isRunning ? ' aria-busy="true" disabled' : ''}><span>${eff.isRunning ? 'running' : 'run now'}</span></button>
      ${eff.activeLane ? `<button type="button" data-sheet-job-lane="${esc(eff.activeLane)}"><span>lane log</span></button>` : ''}
      ${openIss ? `<button type="button" data-sheet-job-issue="${openIss.number}"><span>issue #${openIss.number}</span></button>` : ''}
    </div>
    ${job.skip_reason ? `<p class="sh">skip reason</p><p class="msg a">${esc(job.skip_reason)}</p>` : ''}
    ${metricsHtml}
    ${historyHtml}
    ${job.last_summary ? `<p class="sh">last summary</p><div class="body-md">${esc(job.last_summary)}</div>` : ''}
    ${tail ? `<p class="sh">last output tail</p>${laneLogHtml(tail)}` : ''}
    ${recentEvsHtml}
  </div>`;
}

function openJobIssue(repo, num, fallback = null) {
  const found = (state.issues || []).find((x) => x.repo === repo && Number(x.number) === Number(num));
  if (found) { openIssueSheet(found); return; }
  openIssueSheet({
    repo,
    number: Number(num),
    title: fallback?.title || `issue #${num}`,
    url: fallback?.url || '',
    state: 'open',
    labels: [],
    body: '',
  });
}

function openJobSheet(job) {
  const openIss = jobOpenIssue(job);
  openSheet(`${job.repo} · ${job.job}`, jobSheetHtml(job, {
    events: state.events,
    lanes: state.lanes,
    runningKeys: state.jobRunning,
  }), (root) => {
    root.querySelector('[data-sheet-job-run]')?.addEventListener('click', () => {
      triggerJobRun(job.repo, job.job);
      closeSheet();
    });
    const laneBtn = root.querySelector('[data-sheet-job-lane]');
    if (laneBtn) laneBtn.addEventListener('click', () => openLaneTail(laneBtn.dataset.sheetJobLane));
    const issBtn = root.querySelector('[data-sheet-job-issue]');
    if (issBtn) issBtn.addEventListener('click', () => openJobIssue(job.repo, Number(issBtn.dataset.sheetJobIssue), openIss));
  });
}

function refreshOpenJobSheet() {
  const sheet = typeof $ === 'function' ? $('#sheet') : null;
  if (!sheet || sheet.hidden) return;
  const marker = typeof document !== 'undefined' ? document.querySelector?.('#sheet-body [data-job-sheet]') : null;
  if (!marker) return;
  const repo = marker.dataset?.jobSheetRepo;
  const name = marker.dataset?.jobSheetName;
  const latest = (state.jobs || []).find((j) => j.repo === repo && j.job === name);
  if (!latest) return;
  const body = $('#sheet-body');
  const prevScroll = body?.scrollTop || 0;
  openJobSheet(latest);
  if (body && prevScroll) body.scrollTop = prevScroll;
}

const jobRunPending = new Map();

function clearJobRunPending(key) {
  const entry = jobRunPending.get(key);
  if (entry?.timer != null && typeof clearTimeout === 'function') clearTimeout(entry.timer);
  jobRunPending.delete(key);
  state.jobRunning.delete(key);
}

function reconcileJobRunning(nowMs = Date.now()) {
  if (!jobRunPending.size) return false;
  let changed = false;
  for (const [key, entry] of [...jobRunPending.entries()]) {
    if (entry.inFlight) continue;
    const { repo, jobName } = entry;
    const job = (state.jobs || []).find((j) => j.repo === repo && j.job === jobName) || { repo, job: jobName };
    const live = hasLiveJobLane(job, state.lanes);
    const raw = String(job?.status || '').trim().toLowerCase();
    const completedNew = Number(job?.last_run_at) > entry.prevLastRunAt && Boolean(savedJobStatus(raw));
    const expired = entry.expiresAt > 0 && nowMs >= entry.expiresAt;
    if (live || completedNew || expired) {
      clearJobRunPending(key);
      changed = true;
    }
  }
  return changed;
}

async function triggerJobRun(repo, jobName, fetchFn = fetch) {
  const key = `${repo}/${jobName}`;
  if (state.jobRunning.has(key)) return;
  const existing = (state.jobs || []).find((j) => j.repo === repo && j.job === jobName);
  const prevLastRunAt = Number(existing?.last_run_at) || 0;
  state.jobRunning.add(key);
  jobRunPending.set(key, { repo, jobName, inFlight: true, prevLastRunAt, expiresAt: 0, timer: null });
  if (state.tab === 'jobs') renderJobs();
  refreshOpenJobSheet();
  syncHeader();
  let keepPending = false;
  try {
    const r = await fetchFn(`/api/v1/jobs/${encodeURIComponent(repo)}/${encodeURIComponent(jobName)}/run`, {
      method: 'POST',
      cache: 'no-store',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ force: true }),
    });
    builds?.seen?.('x-build', r.headers?.get?.('x-build'));
    if (r.status === 409) {
      showToast(`${repo}/${jobName} is already running`, 'a');
      keepPending = true;
    } else if (r.status === 404 || r.status === 405 || r.status === 501) {
      showToast('single-job run not available on this drover server yet', 'a');
      return;
    } else if (!r.ok) {
      let txt = `${r.status}`;
      try { const j = await r.json(); txt = j.error || txt; } catch {}
      throw new Error(txt);
    } else {
      showToast(`started ${repo}/${jobName}`, 'g');
      keepPending = true;
    }
    if (keepPending) {
      const entry = jobRunPending.get(key);
      if (entry) {
        entry.inFlight = false;
        entry.expiresAt = Date.now() + JOB_RUN_HOLD_MS;
        if (typeof setTimeout === 'function') {
          entry.timer = setTimeout(() => {
            if (!jobRunPending.has(key)) return;
            clearJobRunPending(key);
            if (state.tab === 'jobs') renderJobs();
            refreshOpenJobSheet();
            syncHeader();
          }, JOB_RUN_HOLD_MS);
        }
      }
      await refresh(true);
      reconcileJobRunning();
    }
  } catch (e) {
    keepPending = false;
    showToast(`run ${jobName} failed: ${e.message}`, 'r');
  } finally {
    if (!keepPending) clearJobRunPending(key);
    if (state.tab === 'jobs') renderJobs();
    refreshOpenJobSheet();
    syncHeader();
  }
}

async function triggerFleetOp(opId) {
  const op = FLEET_OPS.find((x) => x.id === opId);
  if (!op || state.opsBusy.has(op.id)) return;
  state.opsBusy.add(op.id);
  if (state.tab === 'jobs') renderJobs();
  showToast(`running ${op.label}…`, 'a');
  try {
    const res = await api(op.path, op.body ? { method: 'POST', body: JSON.stringify({}) } : { method: 'POST' });
    showToast(opsSummary(op.label, res), 'g');
    await refresh(true);
  } catch (e) {
    showToast(`${op.label} failed: ${e.message}`, 'r');
  } finally {
    state.opsBusy.delete(op.id);
    if (state.tab === 'jobs') renderJobs();
  }
}

function renderJobs(nowSec = Math.floor(Date.now() / 1000)) {
  const repos = state.status?.repos || [];
  const grouped = groupJobsByRepo(state.jobs || [], repos, state.lanes || [], state.jobRunning, nowSec);
  const activeRepoNames = new Set(grouped.active.map((g) => g.repo));
  const activeJobCount = grouped.active.reduce((sum, g) => sum + g.jobs.length, 0);

  const opsHtml = FLEET_OPS.map((op) => {
    const busy = state.opsBusy.has(op.id);
    return `<button type="button" data-fleet-op="${esc(op.id)}"${busy ? ' aria-busy="true" disabled' : ''}><span>${esc(op.label)}</span></button>`;
  }).join('');

  const activeRepoChips = grouped.active.map((g) => {
    const isOn = state.repoFilter === g.repo;
    const suffix = g.running ? ` · ${g.running}▶` : (g.due ? ` · ${g.due} due` : '');
    return `<button type="button" class="${isOn ? 'on' : ''}" data-job-repo="${esc(g.repo)}"><span>● ${esc(g.repo)} ${g.jobs.length}${suffix}</span></button>`;
  }).join('');

  const renderGroupSection = (g, showPausedBadge = false) => `
    <p class="sh">${esc(g.repo)} (${g.jobs.length})${showPausedBadge ? ' <span class="lbl paused">paused</span>' : ''}</p>
    <div class="list" data-jobs-group="${esc(g.repo)}">
      ${g.jobs.map((j) => jobRowHtml(j, { lanes: state.lanes, runningKeys: state.jobRunning, nowSec })).join('')}
    </div>`;

  let bodyHtml = '';
  if (state.jobsStatus === 'unsupported') {
    bodyHtml = `
      <p class="msg a" data-jobs-unsupported>scheduled jobs list (<code>/api/v1/jobs</code>) is not exposed by this drover server yet — fleet ops above remain available.</p>`;
  } else {
    const errBanner = state.jobsStatus === 'error'
      ? `<p class="msg r" data-jobs-error>failed to load jobs: ${esc(state.jobsError || 'unavailable')} <button type="button" data-jobs-retry><span>retry</span></button></p>`
      : '';
    if (state.repoFilter) {
      const target = [...grouped.active, ...grouped.paused].find((g) => g.repo === state.repoFilter);
      bodyHtml = errBanner + (target
        ? renderGroupSection(target, target.paused)
        : `<p class="m" style="padding:12px 0">no scheduled jobs for ${esc(state.repoFilter)}</p>`);
    } else {
      const activeHtml = grouped.active.length
        ? grouped.active.map((g) => renderGroupSection(g, false)).join('')
        : (grouped.paused.length ? '<p class="m" style="padding:8px 0">no active repo jobs</p>' : '<p class="m" style="padding:12px 0">no scheduled jobs configured</p>');
      const pausedDisclosure = grouped.paused.length ? `
        <div class="jobs-paused-wrap">
          <button type="button" id="btn-jobs-paused" class="jobs-paused-btn" data-jobs-paused-toggle aria-expanded="${String(state.jobsPausedExpanded)}">
            <span>paused repos (${grouped.paused.length}) ${state.jobsPausedExpanded ? '▾' : '▸'}</span>
          </button>
        </div>
        ${state.jobsPausedExpanded ? `<div data-jobs-paused-list>${grouped.paused.map((g) => renderGroupSection(g, true)).join('')}</div>` : ''}` : '';
      bodyHtml = errBanner + activeHtml + pausedDisclosure;
    }
  }

  $('#main').innerHTML = `
    <div class="tabh">
      <span class="tw"><b>jobs</b> <span class="m">· schedule &amp; ratchet</span></span>
    </div>
    <div class="jobs-ops" data-jobs-ops>${opsHtml}</div>
    ${state.jobsStatus !== 'unsupported' ? `
    <div class="chips" data-jobs-repos>
      <button type="button" class="${!state.repoFilter ? 'on' : ''}" data-job-repo=""><span>all ${activeJobCount}</span></button>
      ${activeRepoChips}
      ${state.repoFilter && !activeRepoNames.has(state.repoFilter) ? `<button type="button" class="on" data-job-repo=""><span>repo:${esc(state.repoFilter)} ×</span></button>` : ''}
    </div>` : ''}
    ${bodyHtml}
  `;

  document.querySelectorAll('[data-fleet-op]').forEach((btn) => {
    btn.addEventListener('click', () => triggerFleetOp(btn.dataset.fleetOp));
  });
  document.querySelectorAll('[data-job-repo]').forEach((btn) => {
    btn.addEventListener('click', () => {
      const rname = btn.dataset.jobRepo;
      state.repoFilter = rname && state.repoFilter !== rname ? rname : '';
      renderJobs();
    });
  });
  document.querySelector('[data-jobs-paused-toggle]')?.addEventListener('click', () => {
    state.jobsPausedExpanded = !state.jobsPausedExpanded;
    localStorage.setItem('drover.jobs-paused-expanded', state.jobsPausedExpanded ? '1' : '0');
    renderJobs();
  });
  document.querySelector('[data-jobs-retry]')?.addEventListener('click', () => refresh(false));
  document.querySelectorAll('[data-job-run-name]').forEach((btn) => {
    btn.addEventListener('click', (e) => {
      e.stopPropagation();
      triggerJobRun(btn.dataset.jobRunRepo, btn.dataset.jobRunName);
    });
  });
  document.querySelectorAll('[data-job-issue-num]').forEach((btn) => {
    btn.addEventListener('click', (e) => {
      e.stopPropagation();
      const repo = btn.dataset.jobIssueRepo;
      const num = Number(btn.dataset.jobIssueNum);
      const job = (state.jobs || []).find((j) => j.repo === repo && jobOpenIssue(j)?.number === num);
      openJobIssue(repo, num, job ? jobOpenIssue(job) : null);
    });
  });
  document.querySelectorAll('[data-job-name]').forEach((row) => {
    row.addEventListener('click', () => {
      const repo = row.dataset.jobRepoRow;
      const name = row.dataset.jobName;
      const job = (state.jobs || []).find((j) => j.repo === repo && j.job === name);
      if (!job) return;
      const eff = effectiveJobStatus(job, state.lanes, state.jobRunning);
      if (eff.isRunning && eff.activeLane) openLaneTail(eff.activeLane);
      else openJobSheet(job);
    });
  });
}

function openSheet(title, html, bindFn) {
  $('#sheet-title').textContent = title;
  $('#sheet-body').innerHTML = html;
  $('#sheet').hidden = false;
  H.classList.add('sheet');
  if (bindFn) bindFn($('#sheet-body'));
}

function closeSheet() {
  $('#sheet').hidden = true;
  H.classList.remove('sheet');
}

function openIssueSheet(it, focusBlockers = false) {
  const q = queueEntry(it.repo, it.number);
  const queued = Boolean(q);
  const stage = q?.stage || it.stage || 'queued';
  const parked = stage === 'parked';
  const { canQueueAct, canRemove, canEnqueue } = issueSheetActions(q, it);
  const blockedBy = q?.blocked_by || [];
  const labels = (it.labels || []).map((l) => `<span class="lbl">${esc(l)}</span>`).join(' ');
  const waiting = q?.waiting || it.waiting;
  const pr = posInt(q?.pr_number) || posInt(it.pr_number);
  const prDraft = Boolean(pr && (isPrDraft(q, state.status) || isPrDraft(it, state.status)));
  const issueHref = anvilLink('issues', it.repo, it.number, q?.issue_url || it.url);
  const prLine = prInlineHtml(
    q ? { ...q, pr_draft: prDraft } : { repo: it.repo, issue: it.number, pr_number: pr, pr_url: it.pr_url, pr_draft: prDraft },
    { ci: false },
  );
  const checks = latestChecks(state.events, it.repo, it.number);
  const verdicts = issueVerdicts(q, state.events || [], it.repo, it.number);
  const repoCfg = (state.status?.repos || []).find((r) => r.name === it.repo);
  const ckSha = String(checks?.data?.head_sha || '');
  const ckNow = checks && (!q?.head_sha || !ckSha || ckSha === q.head_sha) ? (checks.kind === 'checks-pass' ? 'pass' : 'fail') : '';
  const steps = queued ? workflowSteps(q, { roles: repoCfg?.roles || [], checks: ckNow }) : [];
  const loop = queued ? loopInfo(q, state.status) : null;
  const blkOpen = focusBlockers || blockedBy.length > 0;
  const ci = ciChipHtml(ciStatus(q || { repo: it.repo, issue: it.number }, state.events || [], it.repo, it.number, true));
  const mergeShaTag = it.merge_sha
    ? `<span class="lbl ok" data-merge-sha title="${esc(it.merge_sha)}">merged ${esc(String(it.merge_sha).slice(0, 7))}</span>`
    : '';
  const mergedAge = it.merged_at ? ` · merged ${esc(fmtAge(it.merged_at))} ago` : '';
  openSheet(`${it.repo}#${it.number}`, `
    ${stepperHtml(steps, loop)}
    <p><b>${esc(it.title)}</b></p>
    <p class="m">
      state: ${esc(it.state || 'open')} · repo: ${esc(it.repo)} ${it.paused ? '(paused)' : '(active)'}
      ${queued ? ` · stage: ${esc(stage)}` : ''}${mergedAge}
      ${waiting ? ` · ${esc(waiting)}` : ''}
    </p>
    <p class="lnks">
      ${issueHref ? `<a class="lnk" href="${esc(issueHref)}" target="_blank" rel="noopener" data-issue-link>issue #${Number(it.number)}</a>` : ''}
      ${prLine} ${mergeShaTag} ${roundTag(q)} ${ci}
    </p>
    ${labels ? `<p>${labels}</p>` : ''}
    <div class="bar">
      ${prDraft ? `<button id="iss-mark-ready" type="button" class="btn-ready" data-pr-ready-repo="${esc(it.repo)}" data-pr-ready-num="${posInt(pr)}"><span>mark ready</span></button>` : ''}
      ${canQueueAct
        ? `${isFirstInRepo(it.repo, it.number) ? '' : '<button id="iss-top" type="button"><span>move to top</span></button>'}
           <button id="iss-park" type="button"><span>${parked ? 'unpark' : 'park'}</span></button>
           <button id="iss-block" type="button" aria-controls="iss-blk" aria-expanded="${blkOpen}"><span>block</span></button>`
        : ''
      }
      ${canRemove ? '<button id="iss-unqueue" type="button" class="bad"><span>remove from queue</span></button>' : ''}
      ${canEnqueue ? '<button id="iss-enqueue" type="button"><span>enqueue</span></button>' : ''}
      <button id="iss-filter-repo" type="button"><span>filter ${esc(it.repo)}</span></button>
    </div>
    ${canQueueAct ? `
    <div class="fd blk" id="iss-blk"${blkOpen ? '' : ' hidden'}>
      <span class="fk">blocked by</span>
      <input id="iss-blockers" type="text" inputmode="numeric" value="${esc(blockedBy.join(', '))}" placeholder="issue numbers, e.g. 12, 14">
      <button id="iss-blockers-save" type="button"><span>set</span></button>
    </div>` : ''}
    <div data-gates-host>${gatesHtml(checks)}</div>
    <div data-verdicts-host>${verdictsHtml(verdicts, q)}</div>
    <div class="body-md">${esc(it.body || '(no description)')}</div>
  `, (root) => {
    // Older checks may have scrolled out of the board's event window: look them up for this repo.
    if (!checks && pr) loadIssueGates(root.querySelector('[data-gates-host]'), it.repo, it.number);
    bindStepper(root);
    const act = async (name, extra) => {
      if (await queueAction(name, it.repo, it.number, extra)) closeSheet();
    };
    root.querySelector('#iss-mark-ready')?.addEventListener('click', async () => {
      if (await markPrReady(it.repo, pr)) closeSheet();
    });
    root.querySelector('#iss-enqueue')?.addEventListener('click', async () => {
      try {
        await api('/api/v1/queue', {
          method: 'POST',
          body: JSON.stringify({ repo: it.repo, issue: it.number, actor: 'ui' }),
        });
        closeSheet();
        showToast(`queued ${it.repo}#${it.number}`, 'g');
        refresh(true);
      } catch (e) { showToast(e.message, 'r'); }
    });
    root.querySelector('#iss-top')?.addEventListener('click', () => act('top'));
    root.querySelector('#iss-park')?.addEventListener('click', () => act(parked ? 'unpark' : 'park'));
    root.querySelector('#iss-unqueue')?.addEventListener('click', () => act('remove'));
    const blk = root.querySelector('#iss-blockers');
    const saveBlockers = () => act('blockers', { blockers: parseBlockers(blk.value, it.number) });
    root.querySelector('#iss-blockers-save')?.addEventListener('click', saveBlockers);
    blk?.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); saveBlockers(); } });
    const blkRow = root.querySelector('#iss-blk');
    const openBlockers = () => {
      if (!blkRow) return;
      blkRow.hidden = false;
      root.querySelector('#iss-block')?.setAttribute('aria-expanded', 'true');
      blkRow.classList.remove('hl');
      void blkRow.offsetWidth; // restart the highlight on a repeat tap
      blkRow.classList.add('hl');
      blk?.focus();
      blkRow.scrollIntoView?.({ block: 'nearest' });
    };
    root.querySelector('#iss-block')?.addEventListener('click', openBlockers);
    if (focusBlockers) openBlockers();
    root.querySelector('#iss-filter-repo')?.addEventListener('click', () => {
      state.repoFilter = it.repo;
      closeSheet();
      renderQueue();
    });
  });
}

async function loadIssueGates(host, repo, issue) {
  try {
    const evs = await api(`/api/v1/events?repo=${encodeURIComponent(repo)}&limit=500`);
    const list = Array.isArray(evs) ? evs : [];
    const ev = latestChecks(list, repo, issue);
    if (ev && host?.isConnected) host.innerHTML = gatesHtml(ev);
    const verdHost = host?.parentElement?.querySelector?.('[data-verdicts-host]');
    if (verdHost?.isConnected) {
      const q = queueEntry(repo, issue);
      const vs = issueVerdicts(q, list, repo, issue);
      if (vs.length) verdHost.innerHTML = verdictsHtml(vs, q);
    }
  } catch {}
}

function openNewIssueSheet() {
  const repos = state.status?.repos || [];
  const defaultRepo = state.repoFilter || repos[0]?.name || 'drover';
  openSheet('new issue (anvil)', `
    <div class="fd">
      <span class="fk">repo</span>
      <select id="ni-repo" class="inp">
        ${repos.map((r) => `<option value="${esc(r.name)}" ${r.name === defaultRepo ? 'selected' : ''}>${esc(r.name)}</option>`).join('')}
      </select>
    </div>
    <div class="fd">
      <span class="fk">title</span>
      <input id="ni-title" type="text" placeholder="issue title">
    </div>
    <div class="fd">
      <span class="fk">labels</span>
      <input id="ni-labels" type="text" placeholder="comma-separated (optional)">
    </div>
    <div class="fd">
      <span class="fk">enqueue now</span>
      <input id="ni-enqueue" type="checkbox">
    </div>
    <p class="sh">body</p>
    <textarea id="ni-body" class="inp" placeholder="description / acceptance criteria…"></textarea>
    <div class="bar">
      <button id="ni-submit" type="button"><span>create issue</span></button>
    </div>
  `, (root) => {
    root.querySelector('#ni-submit').addEventListener('click', async () => {
      const repo = root.querySelector('#ni-repo').value;
      const title = root.querySelector('#ni-title').value.trim();
      const body = root.querySelector('#ni-body').value;
      const labels = root.querySelector('#ni-labels').value.split(',').map((x) => x.trim()).filter(Boolean);
      const enqueue = root.querySelector('#ni-enqueue').checked;
      if (!title) return showToast('title is required', 'a');
      try {
        const created = await api(`/api/v1/repos/${encodeURIComponent(repo)}/issues`, {
          method: 'POST',
          body: JSON.stringify({ title, body, labels, enqueue, actor: 'ui' }),
        });
        closeSheet();
        showToast(`created ${repo}#${created.number}`, 'g');
        refresh(true);
      } catch (e) {
        showToast(e.message, 'r');
      }
    });
  });
}

function openFleetsSheet() {
  const repos = state.status?.repos || [];
  const counts = new Map();
  for (const it of state.issues) counts.set(it.repo, (counts.get(it.repo) || 0) + 1);
  openSheet(`fleets (${repos.length})`, `
    <div class="bar">
      <button id="fl-all" type="button"><span>show all repos</span></button>
    </div>
    <div class="list">
      ${repos.map((r) => `
        <div class="row tap" data-pick-repo="${esc(r.name)}">
          <div class="rm">
            <span class="rt"><b>${esc(r.name)}</b></span>
            <span class="rs">${counts.get(r.name) || 0} open · ${r.in_flight}/${r.configured_cap} in flight · ${r.queued} queued</span>
          </div>
          <span class="row-act">
            <span class="tag ${r.paused ? 'warn' : 'ok'}">${r.paused ? 'paused' : 'active'}</span>
            <button type="button" class="${r.paused ? 'btn-resume' : 'btn-pause'}" data-toggle-pause="${esc(r.name)}" data-next-paused="${r.paused ? 'false' : 'true'}" data-reopen-fleets="1"><span>${r.paused ? 'resume' : 'pause'}</span></button>
          </span>
        </div>
      `).join('')}
    </div>
  `, (root) => {
    root.querySelector('#fl-all').addEventListener('click', () => {
      state.repoFilter = '';
      closeSheet();
      renderAll();
    });
    bindPauseButtons(root, true);
    root.querySelectorAll('[data-pick-repo]').forEach((row) => {
      row.addEventListener('click', () => {
        state.repoFilter = row.dataset.pickRepo;
        state.queueFilter = 'all';
        closeSheet();
        renderAll();
      });
    });
  });
}

function openHostSheet() {
  openSheet('limits & barn', hostSheetHtml(state.status));
}

function openSetupSheet() {
  const setup = state.setup || normalizeSetup(state.setupRaw, { status: state.status, events: state.events, issues: state.issues });
  const title = setup.available
    ? `setup · ${setup.total} ${setup.total === 1 ? 'gap' : 'gaps'}`
    : 'setup · gaps';
  openSheet(title, setupSheetHtml(setup, { filter: state.setupFilter, busy: state.setupBusy }), (root) => {
    root.querySelector('[data-setup-refresh]')?.addEventListener('click', () => refreshSetup());
    root.querySelectorAll('[data-setup-filter]').forEach((b) => {
      b.addEventListener('click', () => {
        state.setupFilter = b.dataset.setupFilter || 'all';
        openSetupSheet();
      });
    });
    root.querySelectorAll('[data-gap-open-repo]').forEach((row) => {
      row.addEventListener('click', (e) => {
        if (e.target instanceof Element && e.target.closest('a[href]')) return;
        const repo = row.dataset.gapOpenRepo;
        const num = Number(row.dataset.gapOpenNum);
        const q = pickQueueEntry(state.queue, repo, num);
        const it = (state.issues || []).find((x) => x.repo === repo && Number(x.number) === num)
          || (q ? { repo: q.repo, number: q.issue, title: q.title || `(issue #${q.issue})`, state: 'open', labels: [] } : null);
        if (it) openIssueSheet(it);
      });
    });
  });
}

async function refreshSetup() {
  if (state.setupBusy) return;
  state.setupBusy = true;
  const isOpen = () => !$('#sheet').hidden && Boolean(document.querySelector('#sheet-body [data-setup-sheet]'));
  if (isOpen()) openSetupSheet();
  try {
    state.setupRaw = await fetchSetup({ quiet: false });
    syncSetup();
    const s = state.setup;
    if (!s.available) showToast('setup registry unavailable', 'a');
    else showToast(`setup refreshed · ${s.total} ${s.total === 1 ? 'gap' : 'gaps'}`, s.required ? 'a' : 'g');
  } catch (e) {
    showToast(`setup refresh failed: ${e.message}`, 'r');
  } finally {
    state.setupBusy = false;
    if (isOpen()) openSetupSheet();
    renderAll();
  }
}

function evStr(v) {
  return typeof v === 'string' ? v.trim() : '';
}

function evLogText(v) {
  if (typeof v !== 'string') return '';
  return v.replace(/\r\n?/g, '\n').replace(/\s+$/, '');
}

function evValHtml(v) {
  if (typeof v === 'boolean') return `<span class="lbl">${v ? 'yes' : 'no'}</span>`;
  if (typeof v === 'number') return esc(String(v));
  if (typeof v === 'string') {
    const t = v.trim();
    if (/^https?:\/\/\S+$/i.test(t)) return `<a class="lnk" href="${esc(t)}" target="_blank" rel="noopener">${esc(t)}</a>`;
    if (/^[0-9a-f]{40}$/i.test(t) || /^[0-9a-f]{64}$/i.test(t) || (/^[0-9a-f]{12,64}$/i.test(t) && /[a-f]/i.test(t))) {
      return `<button type="button" class="ev-sha-inline" data-copy-sha="${esc(t)}" title="copy ${esc(t)}"><span>${esc(t.slice(0, 7))}</span></button>`;
    }
    if (v.includes('\n')) return `<pre class="ev-log">${esc(v.replace(/\r\n?/g, '\n'))}</pre>`;
    return esc(v);
  }
  if (Array.isArray(v)) {
    if (!v.length) return '<span class="m">none</span>';
    if (v.every((x) => x == null || ['string', 'number', 'boolean'].includes(typeof x))) return esc(v.map((x) => String(x)).join(', '));
    return `<pre class="ev-log">${esc(JSON.stringify(v, null, 2))}</pre>`;
  }
  return `<pre class="ev-log">${esc(JSON.stringify(v, null, 2))}</pre>`;
}

function evKvHtml(pairs) {
  const rows = pairs.filter(([, v]) => v !== null && v !== undefined && v !== '');
  if (!rows.length) return '';
  return `<dl class="ev-kv" data-ev-kv>${rows.map(([k, v]) => `<dt>${esc(k)}</dt><dd>${evValHtml(v)}</dd>`).join('')}</dl>`;
}

function evActionsHtml(ev, linkFn = anvilLink) {
  const d = ev?.data && typeof ev.data === 'object' ? ev.data : {};
  const prNum = posInt(d.pr ?? d.pr_number);
  const issueNum = posInt(ev?.issue ?? d.issue);
  const sha = evStr(d.merge_sha) || evStr(d.head_sha) || evStr(d.sha);
  const rawUrl = evStr(d.url);
  const items = [];
  if (prNum) {
    const prUrlHint = evStr(d.pr_url) || (/\/(?:pulls?|merge_requests)\/\d+(?:[/?#]|$)/i.test(rawUrl) ? rawUrl : '');
    const prHref = linkFn('pulls', ev?.repo, prNum, prUrlHint);
    const diffHref = linkFn('pulls', ev?.repo, prNum, prUrlHint, 'files');
    if (prHref) items.push(`<a class="btn ev-lnk" href="${esc(prHref)}" target="_blank" rel="noopener" data-ev-pr-link><span>Open PR #${prNum} ↗</span></a>`);
    if (diffHref) items.push(`<a class="btn ev-lnk" href="${esc(diffHref)}" target="_blank" rel="noopener" data-ev-diff-link><span>Diff ↗</span></a>`);
  }
  if (issueNum) {
    const issueUrlHint = evStr(d.issue_url) || (/\/issues\/\d+(?:[/?#]|$)/i.test(rawUrl) ? rawUrl : '');
    const issueHref = linkFn('issues', ev?.repo, issueNum, issueUrlHint);
    if (issueHref) items.push(`<a class="btn ev-lnk" href="${esc(issueHref)}" target="_blank" rel="noopener" data-ev-issue-link><span>Issue #${issueNum} ↗</span></a>`);
  }
  if (sha) {
    items.push(`<button type="button" class="ev-sha" data-copy-sha="${esc(sha)}" title="copy ${esc(sha)}"><span>${esc(sha.slice(0, 7))}</span></button>`);
  }
  return items.length ? `<div class="bar ev-act" data-ev-actions>${items.join('')}</div>` : '';
}

function prSummaryHtml(pr, { hadBody = false, eventTitle = '', eventBody = '' } = {}) {
  if (!pr || typeof pr !== 'object') return '';
  const st = pr.draft ? 'draft' : String(pr.state || 'open').toLowerCase();
  const tone = st === 'open' || st === 'merged' ? 'ok' : st === 'closed' ? 'bad' : '';
  const head = evStr(pr.head_branch);
  const base = evStr(pr.base_branch);
  const branchText = head && base ? `${head} → ${base}` : head || base;
  const title = evStr(pr.title);
  const body = evLogText(pr.body);
  const showTitle = Boolean(title && title !== eventTitle);
  const showBody = Boolean(body && (!eventBody || body !== eventBody));
  return `
    <div class="ev-card" data-ev-pr-summary>
      <div class="ev-pr-head">
        <span class="lbl${tone ? ` ${tone}` : ''}" data-ev-pr-state>${esc(st)}</span>
        ${branchText ? `<span class="m">${esc(branchText)}</span>` : ''}
      </div>
      ${showTitle ? `<p class="ev-title" data-ev-pr-title><b>${esc(title)}</b></p>` : ''}
      ${showBody ? mdHtml(body) : (!hadBody && !body ? '<p class="m">(no description)</p>' : '')}
    </div>`;
}

function evFindingsText(d) {
  const parts = [];
  const pushUnique = (s) => {
    const t = evLogText(s);
    if (t && !parts.includes(t)) parts.push(t);
  };
  if (Array.isArray(d.findings) && d.findings.length) {
    const lines = d.findings.map((f) => {
      if (typeof f === 'string') return `- ${f}`;
      if (f && typeof f === 'object') {
        const loc = evStr(f.file || f.path || f.location);
        const msg = evStr(f.message || f.reason || f.summary || f.body) || JSON.stringify(f);
        return loc ? `- \`${loc}\`: ${msg}` : `- ${msg}`;
      }
      return `- ${String(f)}`;
    });
    pushUnique(lines.join('\n'));
  } else {
    pushUnique(d.findings);
  }
  pushUnique(d.reason);
  pushUnique(d.summary);
  pushUnique(d.body);
  pushUnique(d.tail);
  return parts.join('\n\n');
}

function eventBodyHtml(ev, { activeLanes = [], ask = null } = {}) {
  const d = ev?.data && typeof ev.data === 'object' ? ev.data : {};
  const k = String(ev?.kind || '').trim().toLowerCase();
  const cat = eventDrawerKind(k);

  if (cat === 'pr') {
    const prNum = posInt(d.pr ?? d.pr_number);
    const head = evStr(d.head_branch || d.branch);
    const base = evStr(d.base_branch || d.integration || d.into || d.target);
    const branchLabel = head && base ? `${head} → ${base}` : base ? `into ${base}` : head;
    const mergeSha = evStr(d.merge_sha);
    const headSha = evStr(d.head_sha);
    const edited = k === 'pr-edit' ? ['title', 'body', 'base', 'draft'].filter((f) => d[f] === true) : [];
    const kindLabel = k === 'merged' ? 'merged' : k === 'pr-opened' ? 'pr opened' : 'pr edited';
    const badgeCls = k === 'pr-edit' ? 'lbl' : 'lbl ok';
    const titleStr = evStr(d.title);
    const bodyStr = evLogText(d.body);
    const metaPairs = [
      ['pr', prNum ? `#${prNum}` : ''],
      ['branch', branchLabel],
      ['merge sha', mergeSha],
      ['head sha', headSha && headSha !== mergeSha ? headSha : (!mergeSha ? headSha : '')],
      ['updated', edited.length ? edited.join(', ') : ''],
    ];
    return `
      <div class="ev-card" data-ev-pr-meta>
        <div class="ev-pr-head">
          <span class="${badgeCls}">${esc(kindLabel)}</span>
          ${branchLabel ? `<span class="m" data-ev-branch>${esc(branchLabel)}</span>` : '<span class="m" data-ev-branch></span>'}
        </div>
        ${evKvHtml(metaPairs)}
      </div>
      ${titleStr ? `<p class="ev-title"><b>${esc(titleStr)}</b></p>` : ''}
      ${bodyStr ? mdHtml(bodyStr) : ''}
      ${prNum && ev?.repo ? `
        <div class="ev-pr-host" data-ev-pr-host="${prNum}"><p class="m">loading PR #${prNum}…</p></div>
        <details class="ev-fold ev-diff-fold" data-ev-diff="${prNum}">
          <summary class="ev-fold-sum"><span>view diff <i class="ev-tw" aria-hidden="true">▸</i></span></summary>
          <div class="ev-diff-host" data-ev-diff-host><p class="m">expand to load diff…</p></div>
        </details>
      ` : ''}`;
  }

  if (cat === 'checks-pass') return gatesHtml(ev);

  if (cat === 'error') {
    const errText = evLogText(d.error || d.message || d.reason);
    const tailText = evLogText(d.tail || d.stderr || d.output);
    const isChecksFail = k === 'checks-fail';
    const files = Array.isArray(d.files) ? d.files.filter(Boolean) : [];
    const g = isChecksFail ? parseGates(tailText) : null;
    const headline = isChecksFail && g?.failedNames.length
      ? `checks failed: ${g.failedNames.join(', ')}`
      : (errText.split('\n')[0] || (k === 'update-conflict' && files.length ? `update conflict (${files.length} file${files.length === 1 ? '' : 's'})` : (isChecksFail ? 'checks failed' : k || 'error')));
    const pills = g ? gatePills(g) : [];
    const gateBits = [];
    if (g?.total) gateBits.push(`${g.passed}/${g.total - g.skipped} passed`, `${g.failed} failed`);
    if (g?.skipped) gateBits.push(`${g.skipped} skipped`);
    if (g?.secs != null) gateBits.push(fmtSecs(g.secs));
    const extraKv = evKvHtml([
      ['branch', evStr(d.branch)],
      ['remote', evStr(d.remote_url)],
      ['stage', evStr(d.stage)],
      ['lane', evStr(d.lane)],
      ['round', d.round],
      ['exit', d.exit ?? d.exit_code],
      ['files', files.length ? files : ''],
    ]);
    const showErrPre = errText && (errText.includes('\n') || errText.length > 140 || (isChecksFail && errText !== headline));
    const logBlocks = [
      showErrPre ? `<pre class="ev-log" data-ev-log>${esc(errText)}</pre>` : '',
      tailText && tailText !== errText ? `<pre class="ev-log" data-ev-log>${esc(tailText)}</pre>` : '',
    ].filter(Boolean).join('');
    return `
      <div class="ev-banner bad" data-ev-error-banner><b>✗</b> <span>${esc(trunc(headline, 180))}</span></div>
      ${g?.total ? `<p class="m" data-gate-stats>${esc(gateBits.join(' · '))}</p>` : ''}
      ${pills.length ? `<p class="gk-f" data-gate-pills>${pills.map(gatePillHtml).join(' ')}</p>` : ''}
      ${extraKv}
      ${logBlocks}`;
  }

  if (cat === 'verdict') {
    const v = extractVerdict(d);
    const findings = evFindingsText(d);
    const meta = [
      d.round != null ? `<span class="lbl">round ${esc(String(d.round))}</span>` : '',
      evStr(d.agent || d.reviewer) ? `<span class="m">${esc(evStr(d.agent || d.reviewer))}</span>` : '',
    ].filter(Boolean).join(' ');
    return `
      <div class="ev-pr-head">
        <span class="ev-verdict ${v.tone}" data-ev-verdict="${v.label.toLowerCase()}">${esc(v.label)}</span>
        ${meta}
      </div>
      ${findings ? mdHtml(findings) : '<p class="m">(no review findings)</p>'}`;
  }

  if (cat === 'ask') {
    if (ask && k !== 'ask-answered') return '<div data-ask-sheet></div>';
    if (k === 'ask-answered') {
      const responder = evStr(d.answered_by || d.responder || ev?.actor) || 'owner';
      const qText = evLogText(d.question);
      const ansRaw = d.answer ?? d.choice ?? d.body;
      const ansText = typeof ansRaw === 'string' ? evLogText(ansRaw) : (ansRaw != null ? String(ansRaw) : '');
      return `
        ${evKvHtml([['ask id', evStr(d.id)], ['responder', responder]])}
        ${qText ? `<p class="sh">question</p>${mdHtml(qText)}` : ''}
        <div class="ev-answer" data-ev-answer>
          <p class="m">answered by <b>${esc(responder)}</b></p>
          ${ansText ? mdHtml(ansText) : '<p class="m">(empty answer)</p>'}
        </div>`;
    }
    const qText = evLogText(d.question || d.body || d.title);
    const opts = Array.isArray(d.options) ? d.options.filter(Boolean) : [];
    return `
      ${evKvHtml([['kind', evStr(d.kind)], ['ask id', evStr(d.id)]])}
      <div data-ev-question>${qText ? mdHtml(qText) : '<p class="m">(no question text)</p>'}</div>
      ${opts.length ? `<p class="sh">options</p><ol class="ev-opts">${opts.map((o) => `<li>${esc(String(o))}</li>`).join('')}</ol>` : ''}`;
  }

  if (cat === 'lane') {
    const laneName = evStr(d.lane || d.name);
    const role = evStr(d.role) || (k.startsWith('spawn-') ? k.slice(6) : '');
    const tail = evLogText(d.tail || d.output || d.error);
    const active = isActiveLane(laneName, activeLanes);
    const kv = evKvHtml([
      ['lane', laneName],
      ['role', role],
      ['stage', evStr(d.stage)],
      ['round', d.round],
      ['branch', evStr(d.branch)],
      ['agent', evStr(d.agent || d.acp)],
      ['account', evStr(d.account)],
      ['reason', evStr(d.reason || d.action)],
      ['exit', d.exit ?? d.exit_code],
      ['open pr', typeof d.has_open_pr === 'boolean' ? d.has_open_pr : ''],
      ['silent', d.silent_secs != null && d.silent_secs !== '' ? fmtSecs(Number(d.silent_secs)) : ''],
      ['respawns', d.respawns],
    ]);
    return `
      <div class="ev-card" data-ev-lane>
        ${kv || '<p class="m">(no lane details)</p>'}
        ${active ? `<div class="bar"><button type="button" class="ev-jump-lane" data-jump-lane="${esc(laneName)}"><span>view lane log ↗</span></button></div>` : ''}
      </div>
      ${tail ? `<p class="sh">tail</p><div class="ev-card" data-ev-lane-tail>${laneLogHtml(tail)}</div>` : ''}`;
  }

  const titleStr = evStr(d.title);
  const bodyStr = evLogText(d.body);
  const rest = Object.entries(d).filter(([key]) => key !== 'title' && key !== 'body');
  const kv = evKvHtml(rest);
  return `
    ${titleStr ? `<p class="ev-title"><b>${esc(titleStr)}</b></p>` : ''}
    ${bodyStr ? mdHtml(bodyStr) : ''}
    ${kv ? `<div class="ev-card">${kv}</div>` : (!titleStr && !bodyStr ? '<p class="m">(no details)</p>' : '')}`;
}

function eventSheetHtml(ev, { linkFn = anvilLink, activeLanes = [], ask = null } = {}) {
  const tsText = ev?.ts ? new Date(ev.ts * 1000).toLocaleString() : '';
  const metaBits = [
    `${ev?.repo || ''}${ev?.issue != null ? `#${ev.issue}` : ''}`,
    tsText,
    ev?.actor ? `actor: ${ev.actor}` : '',
  ].filter(Boolean);
  const cat = eventDrawerKind(ev?.kind);
  return `
    <div class="ev-meta">
      <span>${esc(metaBits.join(' · '))}</span>
      ${ev?.kind ? `<span class="lbl">${esc(ev.kind)}</span>` : ''}
    </div>
    ${evActionsHtml(ev, linkFn)}
    <div class="ev-body" data-ev-view="${esc(cat)}">${eventBodyHtml(ev, { activeLanes, ask })}</div>
    <details class="ev-fold ev-raw" data-raw-json>
      <summary class="ev-fold-sum"><span>raw json <i class="ev-tw" aria-hidden="true">▸</i></span></summary>
      <pre class="ev-json">${esc(JSON.stringify(ev?.data ?? null, null, 2))}</pre>
    </details>`;
}

function openEventSheet(ev) {
  const s = eventSummary(ev);
  const d = ev?.data && typeof ev.data === 'object' ? ev.data : {};
  // A still-open ask gets its full interactive card (gallery, approval verbs) in the sheet.
  const kindNorm = String(ev?.kind || '').trim().toLowerCase();
  const ask = eventDrawerKind(kindNorm) === 'ask' && kindNorm !== 'ask-answered' && d.id ? findAsk(d.id) : null;
  const activeLanes = [...(state.lanes || []), ...(state.status?.active_lanes || [])];
  openSheet(`${s.title}`, eventSheetHtml(ev, { linkFn: anvilLink, activeLanes, ask }), (root) => {
    if (ask && root.querySelector('[data-ask-sheet]')) renderAskCards(root.querySelector('[data-ask-sheet]'), [ask]);

    root.querySelectorAll('[data-copy-sha]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        const sha = btn.dataset.copySha;
        if (!sha) return;
        try {
          if (!(await copyText(sha))) throw new Error('copy failed');
          btn.classList.add('ok');
          showToast(`copied ${sha.slice(0, 7)}`, 'g');
          setTimeout(() => btn.classList.remove('ok'), 1200);
        } catch {
          showToast('copy failed', 'r');
        }
      });
    });

    const jumpBtn = root.querySelector('[data-jump-lane]');
    if (jumpBtn) {
      jumpBtn.addEventListener('click', () => openLaneTail(jumpBtn.dataset.jumpLane));
    }

    const prHost = root.querySelector('[data-ev-pr-host]');
    if (prHost && ev.repo) {
      const prNum = Number(prHost.dataset.evPrHost);
      const eventTitle = evStr(d.title);
      const eventBody = evLogText(d.body);
      const hadBody = Boolean(eventBody);
      api(`/api/v1/repos/${encodeURIComponent(ev.repo)}/prs?open=false`).then((list) => {
        if (!prHost.isConnected) return;
        const prs = Array.isArray(list) ? list : [];
        const match = prs.find((p) => Number(p.number) === prNum);
        if (match) {
          prHost.innerHTML = prSummaryHtml(match, { hadBody, eventTitle, eventBody });
          const brEl = root.querySelector('[data-ev-branch]');
          if (brEl && (match.head_branch || match.base_branch)) {
            const full = match.head_branch && match.base_branch
              ? `${match.head_branch} → ${match.base_branch}`
              : (match.head_branch || match.base_branch);
            if (!brEl.textContent || (brEl.textContent.startsWith('into ') && match.head_branch)) {
              brEl.textContent = full;
            }
          }
        } else {
          prHost.innerHTML = hadBody
            ? ''
            : `<p class="m">PR #${prNum} details unavailable — open PR or expand diff below.</p>`;
        }
      }).catch((e) => {
        if (prHost.isConnected) prHost.innerHTML = `<p class="m">could not load PR #${prNum}: ${esc(e.message)}</p>`;
      });
    }

    const diffFold = root.querySelector('[data-ev-diff]');
    if (diffFold && ev.repo) {
      const prNum = Number(diffFold.dataset.evDiff);
      const diffHost = diffFold.querySelector('[data-ev-diff-host]');
      let loaded = false;
      diffFold.addEventListener('toggle', async () => {
        if (!diffFold.open || loaded || !diffHost) return;
        loaded = true;
        diffHost.innerHTML = '<p class="m">loading diff…</p>';
        try {
          const text = await fetchPrDiff(ev.repo, prNum);
          if (diffHost.isConnected) diffHost.innerHTML = diffHtml(text);
        } catch (e) {
          loaded = false;
          if (diffHost.isConnected) diffHost.innerHTML = `<p class="msg r">diff unavailable: ${esc(e.message)}</p>`;
        }
      });
    }
  });
}

async function openBacklogSheet(initialRepo = '') {
  const repos = state.status?.repos || [];
  let repo = initialRepo || state.repoFilter || repos.find((r) => !r.paused)?.name || repos[0]?.name || '';
  if (!repo) {
    openSheet('backlog', '<p class="m">no repos attached</p>');
    return;
  }
  const repoOpts = repos.some((r) => r.name === repo)
    ? repos
    : [{ name: repo }, ...repos];
  openSheet(`backlog · ${repo}`, `
    <div class="bl-bar">
      <select id="bl-repo" class="inp" aria-label="repository">
        ${repoOpts.map((r) => `<option value="${esc(r.name)}"${r.name === repo ? ' selected' : ''}>${esc(r.name)}</option>`).join('')}
      </select>
      <input id="bl-search" type="search" placeholder="filter backlog (#num, title, label)…">
    </div>
    <div data-backlog-host><p class="m">loading open issues for ${esc(repo)}…</p></div>
  `, (root) => {
    const host = root.querySelector('[data-backlog-host]');
    const sel = root.querySelector('#bl-repo');
    const inp = root.querySelector('#bl-search');
    let rawIssues = [];
    let loadedRepo = '';
    let query = '';
    const queuedNow = new Set();
    let seq = 0;

    const renderList = () => {
      if (!host || loadedRepo !== repo) return;
      const currentRepo = loadedRepo;
      const filtered = filterBacklogIssues(rawIssues, state.queue, currentRepo, query)
        .filter((it) => !queuedNow.has(queueKey(currentRepo, it.number)));
      host.innerHTML = backlogListHtml(filtered, currentRepo);
      host.querySelectorAll('[data-backlog-queue]').forEach((btn) => {
        btn.addEventListener('click', async (e) => {
          e.stopPropagation();
          const targetRepo = currentRepo;
          const num = Number(btn.dataset.backlogQueue);
          btn.disabled = true;
          btn.setAttribute('aria-busy', 'true');
          try {
            await api('/api/v1/queue', {
              method: 'POST',
              body: JSON.stringify({ repo: targetRepo, issue: num, actor: 'ui' }),
            });
            queuedNow.add(queueKey(targetRepo, num));
            showToast(`queued ${targetRepo}#${num}`, 'g');
            if (repo === targetRepo && loadedRepo === targetRepo && host.isConnected !== false) renderList();
            refresh(true);
          } catch (err) {
            if (btn.isConnected !== false) {
              btn.disabled = false;
              btn.removeAttribute('aria-busy');
            }
            showToast(`queue ${targetRepo}#${num} failed: ${err.message}`, 'r');
          }
        });
      });
      host.querySelectorAll('[data-backlog-item]').forEach((row) => {
        row.addEventListener('click', (e) => {
          if (e.target instanceof Element && e.target.closest('button, a[href]')) return;
          const num = Number(row.dataset.backlogItem);
          const it = filtered.find((x) => Number(x.number) === num);
          if (!it) return;
          const rObj = repos.find((r) => r.name === currentRepo);
          openIssueSheet({ ...it, repo: currentRepo, paused: Boolean(rObj?.paused) });
        });
      });
    };

    const loadRepo = async (nextRepo) => {
      const targetRepo = nextRepo;
      repo = targetRepo;
      loadedRepo = '';
      rawIssues = [];
      const mySeq = ++seq;
      const titleEl = $('#sheet-title');
      if (titleEl) titleEl.textContent = `backlog · ${targetRepo}`;
      if (host) host.innerHTML = `<p class="m">loading open issues for ${esc(targetRepo)}…</p>`;
      try {
        const res = await api(`/api/v1/repos/${encodeURIComponent(targetRepo)}/issues`);
        if (mySeq !== seq || repo !== targetRepo || host?.isConnected === false) return;
        rawIssues = Array.isArray(res) ? res : [];
        loadedRepo = targetRepo;
        renderList();
      } catch (e) {
        if (mySeq !== seq || repo !== targetRepo || host?.isConnected === false) return;
        if (host) host.innerHTML = `<p class="msg r">${esc(e.message)}</p>`;
      }
    };

    sel?.addEventListener('change', () => loadRepo(sel.value));
    inp?.addEventListener('input', () => { query = inp.value; renderList(); });
    loadRepo(repo);
  });
}

async function laneAction(act, name) {
  if (act !== 'stop' && act !== 'kill') return false;
  try {
    await api(`/api/v1/lanes/${encodeURIComponent(name)}/${act}`, {
      method: 'POST',
      body: JSON.stringify({ actor: 'ui' }),
    });
    showToast(`${act === 'kill' ? 'killed' : 'stopped'} ${name}`, 'g');
    refresh(true);
    return true;
  } catch (e) {
    showToast(`${act} failed: ${e.message}`, 'r');
    return false;
  }
}

async function openLaneTail(name) {
  const lane = (state.lanes || []).find((l) => l.name === name) || { name };
  const disp = laneDisplay(lane);
  const issueRepo = disp.kind === 'issue' ? disp.repo : lane.repo;
  const issueNum = disp.kind === 'issue' ? disp.issue : posInt(lane.issue);
  const q = issueRepo && issueNum ? queueEntry(issueRepo, issueNum) : null;
  const loadTail = async (logHost) => {
    if (!logHost) return;
    logHost.innerHTML = '<p class="m">loading log tail…</p>';
    try {
      const res = await api(`/api/v1/lanes/${encodeURIComponent(name)}/tail?lines=140`);
      if (logHost.isConnected !== false) logHost.innerHTML = laneLogHtml(res.tail);
    } catch (e) {
      if (logHost.isConnected !== false) logHost.innerHTML = `<p class="msg r">${esc(e.message)}</p>`;
    }
  };
  openSheet(`lane · ${name}`, `
    ${laneSheetHeaderHtml(lane, q)}
    <div data-lane-log><p class="m">loading log tail…</p></div>
  `, (root) => {
    const logHost = root.querySelector('[data-lane-log]');
    const stopBtn = root.querySelector('#lane-stop');
    const killBtn = root.querySelector('#lane-kill');
    const confirmBox = root.querySelector('#lane-kill-confirm');
    const killYes = root.querySelector('#lane-kill-yes');
    const killNo = root.querySelector('#lane-kill-no');
    stopBtn?.addEventListener('click', async () => {
      stopBtn.disabled = true;
      stopBtn.setAttribute('aria-busy', 'true');
      const ok = await laneAction('stop', name);
      if (ok) closeSheet();
      else { stopBtn.disabled = false; stopBtn.removeAttribute('aria-busy'); }
    });
    killBtn?.addEventListener('click', () => {
      if (confirmBox) confirmBox.hidden = false;
    });
    killNo?.addEventListener('click', () => {
      if (confirmBox) confirmBox.hidden = true;
    });
    killYes?.addEventListener('click', async () => {
      killYes.disabled = true;
      killYes.setAttribute('aria-busy', 'true');
      const ok = await laneAction('kill', name);
      if (ok) closeSheet();
      else { killYes.disabled = false; killYes.removeAttribute('aria-busy'); }
    });
    root.querySelector('#lane-issue')?.addEventListener('click', () => {
      if (!issueRepo || !issueNum) return;
      const iss = (state.issues || []).find((x) => x.repo === issueRepo && x.number === issueNum);
      openIssueSheet(iss || { repo: issueRepo, number: issueNum, title: q?.title || `(issue #${issueNum})`, body: '' });
    });
    root.querySelector('#lane-refresh')?.addEventListener('click', () => loadTail(logHost));
    loadTail(logHost);
  });
}

function openSettingsSheet() {
  const limParts = stripProviderParts(state.status);
  const setup = state.setup || normalizeSetup(null);
  const curScheme = SCHEMES.find((s) => s.id === state.scheme) || SCHEMES[0];
  openSheet('settings', `
    ${pushSupported(window) ? `
    <p class="sh">alerts</p>
    <div class="list">
      <div class="row tap" data-push-toggle>
        <div class="rm">
          <span class="rt">push alerts</span>
          <span class="rs bad" data-push-err hidden></span>
        </div>
        <span class="rv" data-push-state>${pushLabel(null)}</span>
      </div>
    </div>` : ''}
    <p class="sh">limits &amp; barn</p>
    <div class="bar lim-entry">
      <button type="button" data-open-limits><span>limits</span></button>
      ${limParts.length ? `<span class="lim-sum" data-settings-limits>${limParts.join('<span class="m"> · </span>')}</span>` : ''}
    </div>
    <p class="sh">setup &amp; gaps</p>
    <div class="bar lim-entry">
      <button type="button" data-open-setup><span>setup</span></button>
      <span class="lim-sum" data-settings-setup>${setupSummaryHtml(setup)}</span>
    </div>
    <details class="sch-fold" data-scheme-picker>
      <summary class="row tap sch-sum">
        <div class="rm"><span class="rt">colour scheme</span><span class="m">·</span><span class="sch-cur" data-scheme-current>${esc(curScheme ? curScheme.label : state.scheme || '')}</span></div>
        <span class="rv"><i class="sch-tw" aria-hidden="true">▸</i></span>
      </summary>
      <div class="list sch-list">
        ${SCHEMES.map((s) => `
          <div class="row tap${state.scheme === s.id ? ' on' : ''}" data-set-scheme="${esc(s.id)}">
            <div class="rm"><span class="rt">${esc(s.label)}</span></div>
            <span class="rv">${state.scheme === s.id ? '● active' : ''}</span>
          </div>
        `).join('')}
      </div>
    </details>
    <p class="sh">sprite pack</p>
    <div class="chips">
      ${PACKS.map((p) => `<button type="button" class="${state.pack === p ? 'on' : ''}" data-set-pack="${p}"><span>${p}</span></button>`).join('')}
    </div>
  `, (root) => {
    const pushRow = root.querySelector('[data-push-toggle]');
    if (pushRow) bindPushRow(pushRow);
    root.querySelector('[data-open-limits]')?.addEventListener('click', () => openHostSheet());
    root.querySelector('[data-open-setup]')?.addEventListener('click', () => openSetupSheet());
    root.querySelectorAll('[data-set-scheme]').forEach((row) => {
      row.addEventListener('click', () => {
        applyScheme(row.dataset.setScheme);
        closeSheet();
      });
    });
    root.querySelectorAll('[data-set-pack]').forEach((b) => {
      b.addEventListener('click', () => {
        applyPack(b.dataset.setPack);
        closeSheet();
      });
    });
  });
}

// Web Push opt-in row (drover#10, #47): shows this browser's subscription, tap flips it or retries on error.
function bindPushRow(row) {
  const deps = { nav: navigator, api, Notification: window.Notification };
  const val = row.querySelector('[data-push-state]');
  const errEl = row.querySelector('[data-push-err]');
  let st = null;
  let busy = false;
  const setLoading = () => {
    busy = true;
    val.textContent = '…';
    if (val.classList) val.classList.remove('bad');
    if (errEl) { errEl.textContent = ''; errEl.hidden = true; }
  };
  const show = (next) => {
    st = next;
    val.textContent = pushLabel(st);
    const err = st?.error || '';
    if (val.classList) val.classList.toggle('bad', !!err);
    if (row.dataset) {
      if (err) row.dataset.pushError = err;
      else delete row.dataset.pushError;
    }
    if (errEl) {
      errEl.textContent = err;
      errEl.hidden = !err;
    }
  };
  const load = (announce = false) => {
    setLoading();
    return pushStatus(deps).then(show, (e) => {
      const msg = e?.message || 'unavailable';
      show({ error: msg });
      console.warn('push status failed', e);
      if (announce) showToast(`alerts: ${msg}`, 'r');
    }).finally(() => { busy = false; });
  };
  load();
  row.addEventListener('click', async () => {
    if (busy) return;
    if (!st || typeof st.on !== 'boolean') {
      await load(true);
      return;
    }
    const prevOn = st.on;
    setLoading();
    try {
      show(st.on ? { ...(await disablePush(deps)), enabled: st.enabled } : await enablePush(deps));
    } catch (e) {
      const msg = e?.message || 'failed';
      // Re-read the real state: a half-done flip must not leave the row showing the old value.
      await pushStatus(deps).then(
        (real) => show(real.on === prevOn ? { ...real, error: msg } : real),
        (err) => show({ error: err?.message || msg }),
      );
      showToast(`alerts: ${msg}`, 'r');
    } finally {
      busy = false;
    }
  });
}

async function toggleRepoPause(repo, paused, reopenFleets = false) {
  try {
    await api(`/api/v1/repos/${encodeURIComponent(repo)}/pause`, {
      method: 'POST',
      body: JSON.stringify({ paused, actor: 'ui' }),
    });
    showToast(`${paused ? 'paused' : 'resumed'} ${repo}`, 'g');
    await refresh(true);
    if (reopenFleets && !$('#sheet').hidden) openFleetsSheet();
  } catch (e) {
    showToast(`failed: ${e.message}`, 'r');
  }
}

function bindPauseButtons(root, reopenFleets = false) {
  root.querySelectorAll('[data-toggle-pause]').forEach((btn) => {
    btn.addEventListener('click', (e) => {
      e.stopPropagation();
      const repo = btn.dataset.togglePause;
      const nextPaused = btn.dataset.nextPaused === 'true';
      toggleRepoPause(repo, nextPaused, reopenFleets || btn.dataset.reopenFleets === '1');
    });
  });
}

async function triggerDrive(repo) {
  try {
    showToast(repo ? `driving ${repo}…` : 'driving all active repos…', 'a');
    await api('/api/v1/drive', {
      method: 'POST',
      body: JSON.stringify(repo ? { repo } : {}),
    });
    showToast('drive pass complete', 'g');
    refresh(true);
  } catch (e) {
    showToast(`drive error: ${e.message}`, 'r');
  }
}

function renderAll() {
  syncHeader();
  renderAsksBanner();
  renderScene();
  if (state.tab === 'queue') renderQueue();
  else if (state.tab === 'events') renderEvents();
  else if (state.tab === 'jobs') renderJobs();
  else renderLanes();
}

function connectSse() {
  const es = new EventSource('/api/v1/stream');
  es.onopen = () => { state.live = 'on'; syncHeader(); };
  es.addEventListener('update', () => { refresh(true); });
  es.onerror = () => { state.live = 'wait'; syncHeader(); };
}

function setScene(open) {
  state.sceneOpen = Boolean(open);
  localStorage.setItem('drover.scene', state.sceneOpen ? '1' : '0');
  syncHeader();
  renderScene();
}

function setTab(tab) {
  if (!TABS.includes(tab)) return;
  state.tab = tab;
  location.hash = tab;
  localStorage.setItem('drover.tab', tab);
  renderAll();
}

function isTyping(el) {
  return el instanceof Element && Boolean(el.closest('input, textarea, select, [contenteditable]'));
}

// v1 keyboard: 1-4 tabs, s scene, / filter, Esc closes the sheet then the scene; never while typing.
function onShortcut(e) {
  // An open mockup lightbox owns the keyboard: arrows step, Esc closes it, other shortcuts wait.
  if (lightbox) {
    if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') stepLightbox(e.key === 'ArrowLeft' ? -1 : 1);
    else if (e.key === 'Escape') closeLightbox();
    else return;
    e.preventDefault();
    return;
  }
  const a = keyAction({ key: e.key, altKey: e.altKey, ctrlKey: e.ctrlKey, metaKey: e.metaKey, typing: isTyping(e.target) });
  if (!a) return;
  const sheetOpen = !$('#sheet').hidden;
  if (a.type === 'blur') {
    // Esc leaves the field; preventDefault stops a search box's native clear, which skips `input` and desyncs the filter.
    e.preventDefault();
    e.target.blur();
    return;
  }
  if (a.type === 'escape') {
    if (sheetOpen) closeSheet();
    else if (state.sceneOpen) setScene(false);
    else return;
  } else if (sheetOpen) {
    return;
  } else if (a.type === 'tab') {
    if (state.sceneOpen) setScene(false);
    setTab(a.tab);
  } else if (a.type === 'scene') {
    setScene(!state.sceneOpen);
  } else if (a.type === 'filter') {
    if (state.sceneOpen) setScene(false);
    if (state.tab !== 'queue') setTab('queue');
    $('#issue-search')?.focus();
  }
  e.preventDefault();
}

$('#scb').addEventListener('click', () => setScene(!state.sceneOpen));
$('#rf').addEventListener('click', () => refresh(false));
$('#sysb').addEventListener('click', openSettingsSheet);
$('#sheet-close').addEventListener('click', closeSheet);
$('#sheet').addEventListener('click', (e) => { if (e.target === $('#sheet')) closeSheet(); });
document.addEventListener('keydown', onShortcut);
document.addEventListener('click', onGalleryClick, true);

document.querySelectorAll('#nav a').forEach((a) => {
  a.addEventListener('click', (e) => {
    e.preventDefault();
    setTab(a.dataset.tab);
  });
});

window.addEventListener('hashchange', () => {
  const h = location.hash.replace(/^#/, '');
  if (TABS.includes(h) && h !== state.tab) {
    state.tab = h;
    renderAll();
  }
});

setInterval(syncHeader, 30000);
if (probeSecs > 0) setInterval(probeBuild, probeSecs * 1000);
document.addEventListener('visibilitychange', probeBuild);

if (new URLSearchParams(location.search).has('scene')) {
  localStorage.setItem('drover.scene', state.sceneOpen ? '1' : '0');
  const u = new URL(location.href);
  u.searchParams.delete('scene');
  history.replaceState(null, '', u.pathname + u.search + u.hash);
}

await applyScheme(state.scheme);
await applyPack(state.pack);
await refresh(false);
connectSse();
probeBuild();
