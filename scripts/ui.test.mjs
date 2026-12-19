import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";

const appSrc = fs.readFileSync(path.join(process.cwd(), "dist/app.js"), "utf8");

test("app.js defines required view renderers and pause/resume controls", () => {
  for (const fn of [
    "function renderQueue(",
    "function renderEvents(",
    "function renderLanes(",
    "async function toggleRepoPause(",
    "function bindPauseButtons(",
    "function esc(",
  ]) {
    assert.ok(appSrc.includes(fn), `missing ${fn}`);
  }
});

test("app.js never references removed threads tab or Blocks SDUI", () => {
  assert.ok(!appSrc.includes("data-tab=\"threads\""), "threads tab must stay removed");
  assert.ok(!appSrc.includes("/desk"), "/desk must stay removed");
});

test("app.js renders active repo chips on queue tab", () => {
  assert.ok(appSrc.includes("data-active-repo"), "active repo chips missing");
  assert.ok(appSrc.includes("data-toggle-pause"), "pause/resume toggle missing");
});

test("index.html links the v1 horse app icon and manifest, not a sprite-pack icon", () => {
  const html = fs.readFileSync(path.join(process.cwd(), "dist/index.html"), "utf8");
  assert.ok(html.includes('<link rel="manifest" href="/manifest.webmanifest">'), "manifest link missing");
  assert.ok(html.includes('<link rel="icon" href="/icon-192.png">'), "icon link missing");
  assert.ok(html.includes('<link rel="apple-touch-icon" href="/icon-180.png">'), "apple-touch-icon link missing");
  assert.ok(!/href="\/packs\/[^"]*icon/.test(html), "app icon must not come from a sprite pack");
  for (const f of ["icon-180.png", "icon-192.png", "icon-512.png", "manifest.webmanifest"]) {
    assert.ok(fs.existsSync(path.join(process.cwd(), "dist", f)), `dist/${f} missing`);
  }
  const manifest = JSON.parse(fs.readFileSync(path.join(process.cwd(), "dist/manifest.webmanifest"), "utf8"));
  assert.deepEqual(manifest.icons.map((i) => i.src).sort(), ["icon-180.png", "icon-192.png", "icon-512.png"]);
});

// ---- #2: v1 interactive Needs-You ask cards (#cards + Scene .hn) ----
import vm from "node:vm";

const slice = (src, from, to) => {
  const a = src.indexOf(from);
  const b = src.indexOf(to, a + 1);
  assert.ok(a >= 0 && b > a, `cannot slice ${from}..${to}`);
  return src.slice(a, b);
};

function askSandbox(store = {}) {
  const calls = [];
  const toasts = [];
  const host = { dataset: {}, innerHTML: "", addEventListener() {}, querySelector() { return null; }, querySelectorAll() { return []; } };
  const ctx = {
    localStorage: {
      getItem: (k) => (k in store ? store[k] : null),
      setItem: (k, v) => { store[k] = String(v); },
    },
    document: { activeElement: null },
    state: { status: { open_asks: [] } },
    $: () => host,
    api: async (p, o) => { calls.push([p, JSON.parse(o.body)]); return {}; },
    showToast: (m, t) => toasts.push([m, t]),
    refresh: () => {},
    renderAll: () => {},
    Element: class {},
    Date, JSON, Number, Math, String, Object, Set, Map,
    encodeURIComponent,
  };
  vm.createContext(ctx);
  const code = slice(appSrc, "function esc(", "function trunc(") +
    slice(appSrc, "function relAge(", "function dayBucket(") +
    slice(appSrc, "const SNOOZE_KEY", "function renderScene(") +
    "globalThis.__t = { askCardHtml, splitAsks, snoozeAsk, answerAsk, renderAsksBanner, askSnooze: () => askSnooze };";
  vm.runInContext(code, ctx);
  return { t: ctx.__t, ctx, calls, toasts, host, store };
}

const ASK = {
  id: "a1", repo: "drover-ui", issue: 2, kind: "decision",
  question: "Ship <b>it</b>?", options: ["yes & go", "no"],
  created_at: Math.floor(Date.now() / 1000) - 120,
};

test("ask card renders v1 .card with header, kind, age, question, every option, reply and later", () => {
  const { t } = askSandbox();
  const html = t.askCardHtml(ASK);
  assert.match(html, /class="card warn k-ask" data-ask-card="a1"/);
  assert.match(html, /<div class="ch"><b>drover-ui#2<\/b> <span class="tag needs">decision<\/span> <span class="m">2m<\/span>/);
  assert.match(html, /<div class="choice">/);
  assert.match(html, /class="pick" data-ask-opt="1"><span>1\. yes &amp; go<\/span>/);
  assert.match(html, /class="pick" data-ask-opt="2"><span>2\. no<\/span>/);
  assert.match(html, /<form class="other" data-ask-reply>/);
  assert.match(html, /<button type="submit"><span>send<\/span>/);
  assert.match(html, /data-ask-later/);
});

test("ask card escapes API strings", () => {
  const { t } = askSandbox();
  const html = t.askCardHtml({ ...ASK, id: '"x', repo: "<r>", kind: "<k>", options: ["<o>"] });
  assert.ok(!/<b>it<\/b>|<r>|<k>|<o>/.test(html), "raw API html leaked into card");
  assert.ok(html.includes("Ship &lt;b&gt;it&lt;/b&gt;?"));
  assert.ok(html.includes('data-ask-card="&quot;x"'));
});

test("ask card without options still offers reply form", () => {
  const { t } = askSandbox();
  const html = t.askCardHtml({ ...ASK, options: [] });
  assert.ok(!html.includes("data-ask-opt"));
  assert.ok(html.includes("data-ask-reply"));
});

test("option and custom answers POST to the ask answer API; blank reply is ignored", async () => {
  const { t, calls } = askSandbox();
  assert.equal(await t.answerAsk("a1", "2"), true);
  assert.equal(await t.answerAsk("a1", "  ship it  "), true);
  assert.equal(await t.answerAsk("a1", "   "), false);
  assert.deepEqual(calls, [
    ["/api/v1/asks/a1/answer", { choice: "2", actor: "owner" }],
    ["/api/v1/asks/a1/answer", { choice: "ship it", actor: "owner" }],
  ]);
});

test("later snoozes an ask (configurable minutes) and moves it out of the open cards", () => {
  const { t, store } = askSandbox({ "drover.snooze-mins": "5" });
  const before = Date.now();
  t.snoozeAsk("a1");
  const until = JSON.parse(store["drover.ask-snooze"]).a1;
  assert.ok(until >= before + 5 * 60000 && until <= Date.now() + 5 * 60000);
  const { open, later } = t.splitAsks([ASK, { ...ASK, id: "a2" }]);
  assert.deepEqual([...open.map((a) => a.id)], ["a2"]);
  assert.deepEqual([...later.map((a) => a.id)], ["a1"]);
  assert.equal(t.splitAsks([ASK], until + 1).open.length, 1, "snooze expires");
});

test("#cards shows [needs you N] when asks open and stays empty with zero asks", () => {
  const { t, ctx, host } = askSandbox();
  t.renderAsksBanner();
  assert.equal(host.innerHTML, "");
  ctx.state.status.open_asks = [ASK];
  t.renderAsksBanner();
  assert.match(host.innerHTML, /data-ask-jump><span>needs you 1/);
  assert.match(host.innerHTML, /data-ask-card="a1"/);
  t.snoozeAsk("a1");
  t.renderAsksBanner();
  assert.ok(!host.innerHTML.includes("data-ask-card"));
  assert.match(host.innerHTML, /data-ask-unsnooze><span>later 1 · show/);
});

test("snoozes for asks that closed are pruned", () => {
  const { t, ctx, store } = askSandbox();
  t.snoozeAsk("gone");
  ctx.state.status.open_asks = [ASK];
  t.renderAsksBanner();
  assert.deepEqual(JSON.parse(store["drover.ask-snooze"]), {});
});

test("Scene .hn renders the shared interactive ask cards instead of a tap-to-sheet stub", () => {
  const sceneSrc = fs.readFileSync(path.join(process.cwd(), "dist/scene.js"), "utf8");
  assert.ok(sceneSrc.includes("latestCtx.renderAsks(hn, repoAsks)"));
  assert.ok(!sceneSrc.includes("data-scene-ask"), "old non-interactive scene ask stub must be gone");
  assert.ok(appSrc.includes("renderAsks: (host, asks) => renderAskCards(host, splitAsks(asks).open)"));
  assert.ok(!appSrc.includes("ask-banner"), "compact single-line banner replaced by full cards");
});

// ---- #12: queue position numbers + lanes grouped by workflow state ----
function boardSandbox(over = {}) {
  const host = { dataset: {}, innerHTML: "", addEventListener() {}, focus() {}, setSelectionRange() {} };
  const ctx = {
    localStorage: { getItem: () => null, setItem() {} },
    document: { querySelectorAll: () => [], getElementById: () => null },
    location: { hash: "" },
    state: {
      pack: "terminal", themeJson: null, status: { repos: [], open_asks: [] }, stats: null,
      issues: [], queue: [], lanes: [], search: "", repoFilter: "", queueFilter: "queued",
      issueLimit: 80, reposExpanded: false, ...over,
    },
    $: () => host,
    bindPauseButtons() {}, triggerDrive() {}, openFleetsSheet() {}, openNewIssueSheet() {},
    openIssueSheet() {}, openLaneTail() {}, renderAll() {},
    Date, JSON, Number, Math, String, Object, Set, Map, Array, Infinity,
  };
  vm.createContext(ctx);
  const code = slice(appSrc, "function esc(", "function trunc(") +
    slice(appSrc, "function spriteBox(", "let loading") +
    slice(appSrc, "function sparkSvg(", "function classifyEvent(") +
    slice(appSrc, "const LIVE_LANE_STATES", "function openSheet(") +
    "globalThis.__t = { queueRanks, laneGroup, groupLanes, renderQueue, renderLanes };";
  vm.runInContext(code, ctx);
  return { t: ctx.__t, ctx, host };
}

const Q = [
  { repo: "a", issue: 5, stage: "queued", position: 3 },
  { repo: "b", issue: 7, stage: "queued", position: 1 },
  { repo: "a", issue: 9, stage: "impl", position: 0 },
  { repo: "a", issue: 2, stage: "queued", position: 2 },
];
const ranksOf = (m) => Object.fromEntries(m);

test("queueRanks numbers waiting items 1..n in position order, overall and per repo", () => {
  const { t } = boardSandbox();
  assert.deepEqual(ranksOf(t.queueRanks(Q)), { "b#7": 1, "a#2": 2, "a#5": 3 });
  assert.deepEqual(ranksOf(t.queueRanks(Q, "a")), { "a#2": 1, "a#5": 2 });
  // missing position keeps API order after positioned items
  assert.deepEqual(ranksOf(t.queueRanks([{ repo: "x", issue: 1 }, { repo: "x", issue: 2, position: 4 }])), { "x#2": 1, "x#1": 2 });
});

test("queued rows show their rank, sorted by it; in-progress rows get none; search does not renumber", () => {
  const { t, ctx, host } = boardSandbox({ queue: Q });
  t.renderQueue();
  const nums = [...host.innerHTML.matchAll(/<span class="qn"[^>]*>(\d+)<\/span>\s*<span class="rsg">[\s\S]*?<b>([^<]+)<\/b>/g)].map((m) => `${m[1]}:${m[2]}`);
  assert.deepEqual(nums, ["1:b#7", "2:a#2", "3:a#5"]);
  assert.ok(!/class="qn"[^>]*>\d+<\/span>\s*<span class="rsg">[\s\S]{0,200}a#9/.test(host.innerHTML), "in-progress row must not be numbered");
  ctx.state.repoFilter = "a";
  t.renderQueue();
  assert.match(host.innerHTML, /class="qn"[^>]*>1<\/span>[\s\S]*?<b>a#2<\/b>/);
  assert.match(host.innerHTML, /class="qn"[^>]*>2<\/span>[\s\S]*?<b>a#5<\/b>/);
  ctx.state.search = "a#5";
  t.renderQueue();
  assert.match(host.innerHTML, /class="qn"[^>]*>2<\/span>[\s\S]*?<b>a#5<\/b>/);
});

test("laneGroup sorts lanes into needs / working / gate / recent", () => {
  const { t } = boardSandbox();
  const g = (l, q, asked) => t.laneGroup(l, q, asked);
  assert.equal(g({ state: "working", role: "impl" }), "working");
  assert.equal(g({ state: "running", role: "fix" }), "working");
  assert.equal(g({ state: "running", role: "design" }), "working");
  assert.equal(g({ state: "running", role: "architect" }), "working");
  assert.equal(g({ state: "running", role: "rev" }), "gate");
  assert.equal(g({ state: "running", role: "impl" }, { stage: "checking" }), "gate");
  assert.equal(g({ state: "running", role: "impl" }, { stage: "waiting-ask" }), "needs");
  assert.equal(g({ state: "idle", role: "impl" }, { stage: "impl", waiting: "blocked by #3" }), "needs");
  assert.equal(g({ state: "working", role: "impl" }, null, true), "needs");
  assert.equal(g({ state: "blocked", role: "impl" }), "needs");
  assert.equal(g({ state: "exited", role: "impl" }, null, true), "recent");
  assert.equal(g({ state: "done", role: "rev" }), "recent");
});

test("[lanes] renders grouped sections with counts in fixed order and hides empty ones", () => {
  const lanes = [
    { name: "l1", repo: "a", issue: 1, role: "impl", state: "working" },
    { name: "l2", repo: "a", issue: 2, role: "rev", state: "running" },
    { name: "l3", repo: "a", issue: 3, role: "impl", state: "running" },
    { name: "l4", repo: "a", issue: 4, role: "impl", state: "exited" },
    { name: "<l5>", repo: "a", issue: 5, role: "fix", state: "working" },
  ];
  const { t, host } = boardSandbox({
    lanes,
    queue: [{ repo: "a", issue: 3, stage: "waiting-ask" }],
    status: { repos: [], open_asks: [] },
  });
  t.renderLanes();
  const heads = [...host.innerHTML.matchAll(/<p class="sh[^"]*">([^<]+)<\/p><div class="list" data-lane-group="(\w+)">/g)].map((m) => `${m[2]}=${m[1]}`);
  assert.deepEqual(heads, ["needs=needs you / blocked (1)", "working=working (2)", "gate=at the gate (1)", "recent=recent / done (1)"]);
  assert.ok(host.innerHTML.includes("&lt;l5&gt;") && !host.innerHTML.includes("<l5>"), "lane names escaped");
  assert.ok(!host.innerHTML.includes("live lanes"), "flat list replaced");

  const empty = boardSandbox({ lanes: [{ name: "x", role: "impl", state: "exited" }] });
  empty.t.renderLanes();
  assert.match(empty.host.innerHTML, /no active lanes running in shed/);
  assert.ok(!empty.host.innerHTML.includes('data-lane-group="working"'));
  assert.match(empty.host.innerHTML, /recent \/ done \(1\)/);
});
