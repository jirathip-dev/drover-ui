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

// The DOM-free helpers between the pure:begin/pure:end markers are imported as their own module.
const pureSrc = (() => {
  const a = appSrc.indexOf("// --- pure:begin");
  const b = appSrc.indexOf("// --- pure:end");
  assert.ok(a >= 0 && b > a, "pure helper block markers missing");
  return appSrc.slice(a, b);
})();
const pure = await import(
  "data:text/javascript," +
    encodeURIComponent(
      pureSrc +
        "\nexport { TABS, MOMENT_MS, queueMoment, laneMoment, momentSnapshot, diffMoments, eventMoments, uniqueMoments, keyAction, repoOrder, toTopOrder, parseBlockers, epicOf, epicSegments, epicProgress };",
    )
);

test("moments: queue stages and lane states map to v1 merged/fail/needs-you", () => {
  assert.equal(pure.MOMENT_MS, 2400);
  assert.equal(pure.queueMoment({ stage: "merged" }), "merged");
  assert.equal(pure.queueMoment({ stage: "waiting-ask" }), "needs-you");
  assert.equal(pure.queueMoment({ stage: "fix", last_verdict: "FAIL: tests" }), "fail");
  assert.equal(pure.queueMoment({ stage: "review", last_verdict: "PASS" }), "");
  assert.equal(pure.laneMoment({ state: "dead" }), "fail");
  assert.equal(pure.laneMoment({ state: "running" }), "");
});

test("moments: only rows newly transitioned since the last snapshot play, never on first load", () => {
  const q1 = [{ repo: "r", issue: 1, stage: "impl" }, { repo: "r", issue: 2, stage: "waiting-ask" }];
  const was = pure.momentSnapshot(q1, [], []);
  assert.deepEqual(pure.diffMoments(null, was), [], "first snapshot plays nothing");
  const q2 = [{ repo: "r", issue: 1, stage: "fix", last_verdict: "FAIL x" }, { repo: "r", issue: 2, stage: "waiting-ask" }];
  const now = pure.momentSnapshot(q2, [{ name: "l1", state: "dead" }], [{ repo: "r", issue: 3 }]);
  assert.deepEqual(pure.diffMoments(was, now), [
    { key: "r#1", k: "fail" },
    { key: "r#3", k: "needs-you" },
    { key: "lane:l1", k: "fail" },
  ]);
});

test("moments: new merged / FAIL verdict / ask events since the last seq play", () => {
  const evs = [
    { seq: 5, kind: "merged", repo: "r", issue: 1 },
    { seq: 6, kind: "merged", repo: "r", issue: 2 },
    { seq: 7, kind: "verdict", repo: "r", issue: 3, data: { body: "FAIL: lint" } },
    { seq: 8, kind: "verdict", repo: "r", issue: 4, data: { body: "PASS" } },
    { seq: 9, kind: "ask-opened", repo: "r", issue: 5 },
  ];
  assert.deepEqual(pure.eventMoments(evs, null), [], "no seq yet: first load plays nothing");
  assert.deepEqual(pure.eventMoments(evs, 5), [
    { key: "r#2", k: "merged" },
    { key: "r#3", k: "fail" },
    { key: "r#5", k: "needs-you" },
  ]);
  assert.deepEqual(pure.uniqueMoments([{ key: "a", k: "fail" }, { key: "a", k: "merged" }]), [{ key: "a", k: "merged" }]);
});

test("keyboard: 1-3 tabs, s scene, / filter, Esc close; ignored while typing or with modifiers", () => {
  assert.deepEqual(pure.keyAction({ key: "1" }), { type: "tab", tab: "queue" });
  assert.deepEqual(pure.keyAction({ key: "2" }), { type: "tab", tab: "events" });
  assert.deepEqual(pure.keyAction({ key: "3" }), { type: "tab", tab: "lanes" });
  assert.equal(pure.keyAction({ key: "4" }), null, "no fourth tab (threads stays removed)");
  assert.deepEqual(pure.keyAction({ key: "s" }), { type: "scene" });
  assert.deepEqual(pure.keyAction({ key: "/" }), { type: "filter" });
  assert.deepEqual(pure.keyAction({ key: "Escape" }), { type: "escape" });
  for (const key of ["1", "s", "/"]) assert.equal(pure.keyAction({ key, typing: true }), null, `typing ${key}`);
  assert.deepEqual(pure.keyAction({ key: "Escape", typing: true }), { type: "blur" });
  assert.equal(pure.keyAction({ key: "1", metaKey: true }), null);
  assert.equal(pure.keyAction({ key: "s", ctrlKey: true }), null);
});

test("queue: move-to-top order and blocker parsing", () => {
  const q = [
    { repo: "a", issue: 3, position: 30 },
    { repo: "b", issue: 9, position: 10 },
    { repo: "a", issue: 1, position: 10 },
    { repo: "a", issue: 2, position: 20 },
  ];
  assert.deepEqual(pure.repoOrder(q, "a"), [1, 2, 3]);
  assert.deepEqual(pure.toTopOrder(q, "a", 3), [3, 1, 2]);
  assert.deepEqual(pure.toTopOrder(q, "a", 1), [1, 2, 3]);
  assert.deepEqual(pure.parseBlockers("14, #12 12  x3", 3), [12, 14]);
  assert.deepEqual(pure.parseBlockers("", 3), []);
  assert.deepEqual(pure.parseBlockers("7 8", 7), [8], "never blocks on itself");
});

test("app.js wires queue actions to drover REST endpoints and moments onto rows", () => {
  for (const s of [
    "/reorder`",
    "/park`",
    "/blockers`",
    "method: 'DELETE'",
    'data-q-act="top"',
    'data-q-act="blockers"',
    'data-q-act="remove"',
    "data-mo-key=",
    "document.addEventListener('keydown', onShortcut)",
    "trackMoments();",
  ]) {
    assert.ok(appSrc.includes(s), `missing ${s}`);
  }
  const css = fs.readFileSync(path.join(process.cwd(), "dist/board.css"), "utf8");
  for (const s of ["[data-mo=fail]", "[data-mo=needs-you]", "mo-hop", "#mo{"]) assert.ok(css.includes(s), `board.css missing ${s}`);
});

// UI build auto-reload (#6): drive dist/build.js with fake effects.
const { createBuildWatcher, fnv1a, probeFingerprint, PROBE_PATHS } = await import(
  new URL("../dist/build.js", import.meta.url).href
);

function rig({ typing = false } = {}) {
  const store = new Map();
  const r = { reloads: 0, defers: [], focusOut: [], typing };
  r.w = createBuildWatcher({
    reload: () => { r.reloads++; },
    isTyping: () => r.typing,
    onDefer: (b) => r.defers.push(b),
    onFocusOut: (fn) => r.focusOut.push(fn),
    storage: { getItem: (k) => (store.has(k) ? store.get(k) : null), setItem: (k, v) => store.set(k, v) },
  });
  r.store = store;
  return r;
}

test("build watcher takes the first id as baseline and reloads once on a newer one", () => {
  const r = rig();
  assert.equal(r.w.seen("ui_build", "aaa"), false);
  assert.equal(r.w.seen("ui_build", "aaa"), false);
  assert.equal(r.reloads, 0);
  assert.equal(r.w.seen("ui_build", "bbb"), true);
  assert.equal(r.w.seen("ui_build", "ccc"), true);
  assert.equal(r.reloads, 1, "only one reload per page");
});

test("build watcher ignores missing ids and keeps sources apart", () => {
  const r = rig();
  for (const b of [null, undefined, "", 7]) assert.equal(r.w.seen("x-build", b), false);
  assert.equal(r.w.has("x-build"), false);
  r.w.seen("x-build", "h1");
  assert.equal(r.w.seen("probe", "other"), false, "a new source sets its own baseline");
  assert.equal(r.reloads, 0);
});

test("build watcher defers while typing and reloads on the next focusout", () => {
  const r = rig({ typing: true });
  r.w.seen("probe", "a");
  r.w.seen("probe", "b");
  assert.equal(r.reloads, 0);
  assert.deepEqual(r.defers, ["b"]);
  assert.equal(r.focusOut.length, 1);
  r.focusOut.shift()(); // still typing: waits again
  assert.equal(r.reloads, 0);
  r.typing = false;
  r.focusOut.shift()();
  assert.equal(r.reloads, 1);
  assert.deepEqual(r.defers, ["b"], "the prompt shows once");
});

test("build watcher caps reloads per build id so a flapping server cannot loop", () => {
  const r = rig();
  r.store.set("drover.reloads:b", "3");
  r.w.seen("ui_build", "a");
  r.w.seen("ui_build", "b");
  assert.equal(r.reloads, 0);
});

test("probe fingerprint prefers etag, hashes bodies otherwise, and fails closed", async () => {
  const files = { "/": "<html>", "/app.js": "x", "/scene.js": "y", "/board.css": "z", "/build.js": "w", "/push.js": "v" };
  const fake = (etag, ok = true) => async (p) => ({
    ok,
    headers: { get: (h) => (h === "etag" && etag ? `"${etag}${p}"` : null) },
    text: async () => files[p],
  });
  const hashed = await probeFingerprint(fake(null));
  assert.equal(hashed.split(".").length, PROBE_PATHS.length);
  assert.ok(hashed.startsWith(`h${fnv1a("<html>")}`));
  files["/scene.js"] = "y2";
  assert.notEqual(await probeFingerprint(fake(null)), hashed, "a changed file changes the fingerprint");
  assert.ok((await probeFingerprint(fake("t1"))).startsWith('e"t1/"'));
  assert.equal(await probeFingerprint(fake(null, false)), null);
});

test("fnv1a matches the reference vectors", () => {
  assert.equal(fnv1a(""), "811c9dc5");
  assert.equal(fnv1a("a"), "e40c292c");
  assert.equal(fnv1a("foobar"), "bf9cf968");
});

test("app.js wires every build signal and the module is served where it imports from", () => {
  assert.ok(appSrc.includes("from '/build.js"), "build.js import missing");
  assert.ok(appSrc.includes("builds.seen('x-build', r.headers.get('x-build'))"), "x-build header unchecked");
  assert.ok(appSrc.includes("builds.seen('ui_build', status?.ui_build)"), "status.ui_build unchecked");
  assert.ok(appSrc.includes("addEventListener('visibilitychange', probeBuild)"), "resume probe missing");
  assert.ok(fs.existsSync(path.join(process.cwd(), "dist/build.js")), "dist/build.js missing");
});

// `drover serve --ui-dir dist` serves dist/ at the site root, so /x.js must be dist/x.js. A path that misses
// 404s: a module import blanks the board, a probe path never fingerprints, so auto-reload never fires.
test("every root module import and probe path names a file served from dist/", () => {
  const dist = path.join(process.cwd(), "dist");
  const served = (p) => {
    const file = p.split("?")[0].replace(/^\//, "");
    return file === "" ? "index.html" : file;
  };
  const urls = [...PROBE_PATHS];
  for (const f of fs.readdirSync(dist).filter((f) => f.endsWith(".js"))) {
    const src = fs.readFileSync(path.join(dist, f), "utf8");
    for (const m of src.matchAll(/\bfrom\s+'(\/[^']+)'/g)) urls.push(m[1]);
  }
  assert.ok(urls.length > PROBE_PATHS.length, "no root imports found");
  for (const u of urls) assert.ok(fs.existsSync(path.join(dist, served(u))), `${u} is not served from dist/`);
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
  const host = { dataset: {}, innerHTML: "", addEventListener() {}, focus() {}, setSelectionRange() {}, querySelectorAll: () => [] };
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
    slice(appSrc, "// --- pure:begin", "// --- pure:end") +
    slice(appSrc, "function spriteBox(", "let loading") +
    slice(appSrc, "const STAGE_TONES", "function renderScene(") +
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

// ---- #11: design / architect approval cards, mockup gallery + lightbox, stage badges ----
function approvalSandbox(asks = []) {
  const s = askSandbox();
  vm.runInContext(
    "globalThis.__t2 = { askImages, askGalleryHtml, approvalChoice, approvalCardHtml, isApprovalAsk, lightboxHtml, stageBadge, renderAskCards };",
    s.ctx,
  );
  s.ctx.state.status.open_asks = asks;
  return { ...s, t2: s.ctx.__t2 };
}

const DESIGN = {
  id: "d 1", repo: "drover-ui", issue: 11, kind: "design",
  question: "Approve the <ask> card design?",
  summary: "Gallery on top, verbs below.",
  questions: ["Keep <later>?", "", "Lightbox swipe?"],
  spec: "# Spec\n<script>x</script>",
  images: ["mock 1.png", { name: "a/b.png", alt: "<phone>" }, { url: "https://evil/x.png" }, ""],
  options: ["Approve and continue", "Request revisions", "Park issue", "Split <it>"],
  created_at: Math.floor(Date.now() / 1000) - 60,
};

test("ask images map to /api/v1/asks/{id}/images/{name} and drop entries without a name", () => {
  const { t2 } = approvalSandbox();
  assert.deepEqual(JSON.parse(JSON.stringify(t2.askImages(DESIGN))), [
    { name: "mock 1.png", alt: "mock 1.png", src: "/api/v1/asks/d%201/images/mock%201.png" },
    { name: "a/b.png", alt: "<phone>", src: "/api/v1/asks/d%201/images/a%2Fb.png" },
  ]);
  assert.equal(t2.askGalleryHtml({ ...DESIGN, images: undefined }), "");
});

test("any ask with images renders a clickable thumbnail gallery", () => {
  const { t } = approvalSandbox();
  const html = t.askCardHtml({ ...ASK, images: ["s.png"] });
  assert.match(html, /<div class="imgs ask-imgs" data-ask-gallery><a href="\/api\/v1\/asks\/a1\/images\/s.png" data-ask-img="0"[^>]*><img src="\/api\/v1\/asks\/a1\/images\/s.png" alt="s.png" loading="lazy"><\/a><\/div>/);
  assert.ok(!t.askCardHtml(ASK).includes("data-ask-gallery"), "no gallery without images");
});

test("design and architect asks render the approval card with summary, questions, spec and the three verbs", () => {
  const { t, t2 } = approvalSandbox();
  for (const kind of ["design", "architect", "Architect"]) assert.ok(t2.isApprovalAsk({ kind }), kind);
  assert.ok(!t2.isApprovalAsk({ kind: "decision" }));
  const html = t.askCardHtml(DESIGN);
  assert.match(html, /class="card warn k-ask k-approve" data-ask-card="d 1"/);
  assert.match(html, /<span class="tag needs">design<\/span>/);
  assert.match(html, /<div class="txt ask-sum">Gallery on top, verbs below.<\/div>/);
  assert.match(html, /data-ask-img="1"/);
  assert.ok(!html.includes("evil"), "off-origin image url must be ignored");
  assert.match(html, /open questions \(2\)<\/p><ol class="ask-oq"><li>Keep &lt;later&gt;\?<\/li><li>Lightbox swipe\?<\/li><\/ol>/);
  assert.match(html, /<details class="ask-spec"><summary>spec preview<\/summary><div class="body-md"># Spec\n&lt;script&gt;x&lt;\/script&gt;<\/div><\/details>/);
  assert.match(html, /data-ask-verb="approve"><span>Approve and continue<\/span>/);
  assert.match(html, /<form class="other" data-ask-reply data-ask-revise>[\s\S]*<span>Request revisions<\/span>/);
  assert.match(html, /data-ask-verb="park"><span>Park issue<\/span>/);
  assert.match(html, /data-ask-opt="4"><span>4\. Split &lt;it&gt;<\/span>/, "non-verb options stay as picks");
  assert.ok(!/data-ask-opt="[123]"/.test(html), "verb options are not duplicated as picks");
  assert.match(html, /data-ask-later/);
  assert.ok(!/<ask>|<later>|<script>|<phone>|<it>/.test(html), "raw API html leaked into approval card");
});

test("approval card omits empty summary, questions and spec sections", () => {
  const { t } = approvalSandbox();
  const html = t.askCardHtml({ id: "x", repo: "r", kind: "architect", question: "ADR?", options: [] });
  for (const s of ["ask-sum", "ask-oq", "ask-spec", "data-ask-gallery"]) assert.ok(!html.includes(s), s);
  assert.match(html, /data-ask-verb="approve"/);
});

test("approval verbs answer with drover's option number, else the label; revisions need feedback", () => {
  const { t2 } = approvalSandbox();
  assert.equal(t2.approvalChoice(DESIGN, "approve"), "1");
  assert.equal(t2.approvalChoice(DESIGN, "park"), "3");
  assert.equal(t2.approvalChoice(DESIGN, "revise", "  bigger thumbs "), "Request revisions: bigger thumbs");
  assert.equal(t2.approvalChoice(DESIGN, "revise", "   "), "");
  const bare = { options: [] };
  assert.equal(t2.approvalChoice(bare, "approve"), "Approve and continue");
  assert.equal(t2.approvalChoice(bare, "park"), "Park issue");
  assert.equal(t2.approvalChoice(bare, "revise", "x"), "Request revisions: x");
  assert.equal(t2.approvalChoice({ options: ["Revise spec", "Approve"] }, "approve"), "2");
  assert.equal(t2.approvalChoice(bare, "nope"), "");
});

test("tapping approval verbs and submitting revisions POSTs the ask answer", async () => {
  const { t2, ctx, calls, toasts } = approvalSandbox([DESIGN]);
  const on = {};
  const host = { dataset: {}, innerHTML: "", addEventListener: (k, f) => { on[k] = f; }, querySelectorAll: () => [] };
  t2.renderAskCards(host, [DESIGN]);
  const card = { dataset: { askCard: "d 1" }, classList: { add() {}, remove() {} } };
  const verb = (v) => {
    const el = Object.assign(new ctx.Element(), { dataset: { askVerb: v } });
    el.closest = (sel) => (sel === "[data-ask-card]" ? card : sel === "[data-ask-verb]" ? el : null);
    return el;
  };
  on.click({ target: verb("approve") });
  on.click({ target: verb("park") });
  const form = {
    hasAttribute: (a) => a === "data-ask-revise",
    elements: { other: { value: "  " } },
    closest: (sel) => (sel === "[data-ask-card]" ? card : sel === "[data-ask-reply]" ? form : null),
  };
  on.submit({ target: form, preventDefault() {} });
  form.elements.other.value = "tighter spacing";
  on.submit({ target: form, preventDefault() {} });
  await new Promise((r) => setTimeout(r, 0));
  assert.deepEqual(calls, [
    ["/api/v1/asks/d%201/answer", { choice: "1", actor: "owner" }],
    ["/api/v1/asks/d%201/answer", { choice: "3", actor: "owner" }],
    ["/api/v1/asks/d%201/answer", { choice: "Request revisions: tighter spacing", actor: "owner" }],
  ]);
  assert.deepEqual(toasts[0], ["say what to revise first", "a"]);
});

test("lightbox shows the image full-screen with prev/next, zoom, open and close", () => {
  const { t2 } = approvalSandbox();
  const imgs = [{ src: "/api/v1/asks/a/images/1.png", alt: "one" }, { src: "/x/2.png", alt: "<two>" }];
  const html = t2.lightboxHtml(imgs, 1);
  assert.match(html, /<img src="\/x\/2.png" alt="&lt;two&gt;" class="" data-iv-zoom>/);
  assert.match(html, /data-iv-step="-1"/);
  assert.match(html, /data-iv-step="1"/);
  assert.match(html, /2\/2 · &lt;two&gt;/);
  assert.match(html, /<a href="\/x\/2.png" target="_blank" rel="noopener">open<\/a>/);
  assert.match(html, /data-iv-close/);
  assert.match(t2.lightboxHtml(imgs, 0, true), /class="zoom" data-iv-zoom>[\s\S]*<span>fit<\/span>/);
  assert.ok(!t2.lightboxHtml([imgs[0]], 0).includes("data-iv-step"), "single image has no prev/next");
  assert.ok(appSrc.includes("document.addEventListener('click', onGalleryClick, true)"), "gallery taps open the lightbox everywhere");
});

test("stage badges colour architect / design / verify on queue and lane rows", () => {
  const { t2 } = approvalSandbox();
  assert.equal(t2.stageBadge("architect"), '<span class="lbl stage s-p" data-stage="architect">architect</span>');
  assert.equal(t2.stageBadge("design"), '<span class="lbl stage s-c" data-stage="design">design</span>');
  assert.equal(t2.stageBadge("verify", " · PR #4"), '<span class="lbl stage s-l" data-stage="verify">verify · PR #4</span>');
  assert.equal(t2.stageBadge("impl"), '<span class="lbl stage s-g" data-stage="impl">impl</span>');
  assert.equal(t2.stageBadge("<x>"), '<span class="lbl stage s-g" data-stage="&lt;x&gt;">&lt;x&gt;</span>');
  assert.equal(t2.stageBadge(""), "");
});

function rowsSandbox(st) {
  const main = { innerHTML: "", addEventListener() {}, focus() {}, setSelectionRange() {}, querySelectorAll: () => [] };
  const ctx = {
    state: { pack: "terminal", search: "", repoFilter: "", queueFilter: "all", issueLimit: 80, reposExpanded: false, issues: [], ...st },
    $: () => main,
    document: { querySelectorAll: () => [] },
    bindPauseButtons() {}, openFleetsSheet() {}, triggerDrive() {}, openNewIssueSheet() {}, openIssueSheet() {},
    Map, Set, Number, String, Math, Array, Object,
  };
  vm.createContext(ctx);
  vm.runInContext(
    slice(appSrc, "function esc(", "function trunc(") +
      slice(appSrc, "// --- pure:begin", "// --- pure:end") +
      slice(appSrc, "function spriteIcon(", "let loading") +
      slice(appSrc, "const STAGE_TONES", "function renderScene(") +
      slice(appSrc, "function sparkSvg(", "function classifyEvent(") +
      slice(appSrc, "const LIVE_LANE_STATES", "function openSheet(") +
      "globalThis.__r = { renderQueue, renderLanes };",
    ctx,
  );
  return { r: ctx.__r, main };
}

test("queue rows show architect / design / verify stages in progress with badges", () => {
  const { r, main } = rowsSandbox({
    status: { repos: [] },
    queue: ["architect", "design", "verify", "queued"].map((stage, i) => ({ repo: "drover-ui", issue: i + 1, stage, title: `t${i}` })),
  });
  r.renderQueue();
  const inProg = main.innerHTML.split("in progress (3)")[1].split("queued (1)")[0];
  for (const s of ["architect", "design", "verify"]) assert.ok(inProg.includes(`data-stage="${s}"`), s);
  assert.match(main.innerHTML, /queued \(1\)[\s\S]*data-stage="queued"/);
});

test("lane rows show the issue's stage badge, falling back to an architect/design/verify role", () => {
  const { r, main } = rowsSandbox({
    status: { repos: [] },
    queue: [{ repo: "drover-ui", issue: 11, stage: "design" }],
    lanes: [
      { name: "l1", repo: "drover-ui", issue: 11, role: "impl", state: "working", cwd: "/w" },
      { name: "l2", repo: "drover-ui", issue: 12, role: "verify", state: "running", cwd: "/w" },
      { name: "l3", repo: "drover-ui", issue: 13, role: "impl", state: "running", cwd: "/w" },
    ],
  });
  r.renderLanes();
  // lanes are grouped into sections now, so a row runs until the next row or section
  const row = (n) => main.innerHTML.split(`data-lane-name="${n}"`)[1].split(/data-lane-name=|data-lane-group=/)[0];
  assert.match(row("l1"), /data-stage="design"/);
  assert.match(row("l2"), /data-stage="verify"/);
  assert.ok(!row("l3").includes("data-stage"));
});

test("an ask-opened event sheet renders the open ask's full card", () => {
  assert.ok(appSrc.includes("renderAskCards(root.querySelector('[data-ask-sheet]'), [ask])"));
});

test("an open lightbox owns arrows and Esc ahead of the board shortcuts", () => {
  const calls = [];
  const ctx = {
    lightbox: { imgs: [1, 2] },
    stepLightbox: (d) => calls.push(`step${d}`),
    closeLightbox: () => (calls.push("close"), true),
    keyAction: () => (calls.push("shortcut"), null),
    isTyping: () => false,
  };
  vm.createContext(ctx);
  vm.runInContext(slice(appSrc, "function onShortcut(", "$('#scb')") + "globalThis.__k = onShortcut;", ctx);
  const key = (k) => {
    let prevented = false;
    ctx.__k({ key: k, target: {}, preventDefault: () => { prevented = true; } });
    return prevented;
  };
  assert.ok(key("ArrowRight"));
  assert.ok(key("ArrowLeft"));
  assert.ok(key("Escape"));
  assert.ok(!key("q"), "other keys pass through untouched");
  assert.deepEqual(calls, ["step1", "step-1", "close"]);
  ctx.lightbox = null;
  key("Escape");
  assert.deepEqual(calls.at(-1), "shortcut", "with no lightbox, keys go to the board shortcuts");
});

// ---- #15: visual-only epic:<slug> grouping in the Queue view ----
test("epicOf reads the epic:<slug> label; other labels give none", () => {
  assert.equal(pure.epicOf(["bug", "epic:anvil-ui"]), "anvil-ui");
  assert.equal(pure.epicOf(["Epic: big thing "]), "big thing");
  assert.equal(pure.epicOf(["epic", "epic:", "epics:x", "bug"]), "");
  assert.equal(pure.epicOf(undefined), "");
});

test("epicSegments gathers members at the first member's place and keeps order", () => {
  const rows = [
    { n: 1, labels: ["epic:a"] },
    { n: 2, labels: [] },
    { n: 3, labels: ["epic:b"] },
    { n: 4, labels: ["epic:a"] },
  ];
  const segs = pure.epicSegments(rows).map((g) => `${g.epic || "-"}:${g.rows.map((r) => r.n).join(",")}`);
  assert.deepEqual(segs, ["a:1,4", "-:2", "b:3"]);
});

test("epicProgress counts closed or merged members over open + closed issues, deduped", () => {
  const issues = [
    { repo: "r", number: 1, state: "open", labels: ["epic:a"] },
    { repo: "r", number: 2, state: "open", labels: ["epic:a"] },
    { repo: "r", number: 3, state: "closed", labels: ["epic:a"] },
    { repo: "r", number: 1, state: "closed", labels: ["epic:a"] },
    { repo: "s", number: 1, state: "open", labels: ["epic:a"] },
    { repo: "r", number: 9, state: "open", labels: ["bug"] },
  ];
  const p = pure.epicProgress(issues, [{ repo: "r", issue: 2, stage: "merged" }]);
  assert.deepEqual(Object.fromEntries(p), { a: { merged: 2, total: 4 } });
});

const EPIC_ISSUES = [
  { repo: "a", number: 2, title: "two", state: "open", labels: ["epic:anvil-ui"] },
  { repo: "a", number: 5, title: "five", state: "open", labels: ["epic:anvil-ui"] },
  { repo: "b", number: 7, title: "seven", state: "open", labels: ["bug"] },
];
const EPIC_CLOSED = [
  { repo: "a", number: 1, state: "closed", labels: ["epic:anvil-ui"] },
  { repo: "a", number: 3, state: "closed", labels: ["epic:<x>"] },
];
const epicBoard = (over = {}) => boardSandbox({
  queue: Q, issues: EPIC_ISSUES, closedIssues: EPIC_CLOSED,
  epicGroup: true, epicCollapsed: new Set(), ...over,
});

test("[queue] epic header shows slug and n/m merged; members nest under it with their ranks", () => {
  const { t, host } = epicBoard();
  t.renderQueue();
  const h = host.innerHTML;
  assert.match(h, /<button type="button" class="eh" data-epic="anvil-ui" aria-expanded="true">[\s\S]*?<b>epic:anvil-ui<\/b> <span class="m">· 1\/3 merged<\/span>/);
  // rank order 1:b#7, then the epic group (2:a#2, 3:a#5) nested and numbered as before
  const order = [...h.matchAll(/data-epic="([^"]+)"|<div class="row tap( in1)?"[^>]*>\s*<span class="qn"[^>]*>(\d+)<\/span>[\s\S]*?<b>([^<]+)<\/b>/g)]
    .map((m) => (m[1] ? `epic:${m[1]}` : `${m[3]}:${m[4]}${m[2] ? ":in" : ""}`));
  assert.deepEqual(order, ["1:b#7", "epic:anvil-ui", "2:a#2:in", "3:a#5:in"]);
  assert.ok(!h.includes('data-epic="bug"'), "non-epic rows get no header");
  assert.ok(!/<span class="lbl">epic:anvil-ui<\/span>/.test(h), "nested rows drop the redundant epic label chip");
  assert.match(h, /data-epic-toggle/, "group-by-epic toggle shown when epics exist");
});

test("[queue] collapsed epic hides members but keeps the header; grouping off renders flat", () => {
  const c = epicBoard({ epicCollapsed: new Set(["anvil-ui"]) });
  c.t.renderQueue();
  assert.match(c.host.innerHTML, /data-epic="anvil-ui" aria-expanded="false">\s*<span class="ec">▸<\/span>/);
  assert.ok(!c.host.innerHTML.includes("<b>a#2</b>") && !c.host.innerHTML.includes("<b>a#5</b>"));
  assert.ok(c.host.innerHTML.includes("<b>b#7</b>"));

  const off = epicBoard({ epicGroup: false });
  off.t.renderQueue();
  assert.ok(!off.host.innerHTML.includes('class="eh"'));
  assert.ok(off.host.innerHTML.includes('<span class="lbl">epic:anvil-ui</span>'), "flat rows keep the label");
  assert.match(off.host.innerHTML, /class="qn"[^>]*>2<\/span>[\s\S]*?<b>a#2<\/b>/);
});

test("[queue] no epic labels: no headers, no toggle, rows unchanged", () => {
  const { t, host } = boardSandbox({ queue: Q, issues: [EPIC_ISSUES[2]], closedIssues: [], epicGroup: true, epicCollapsed: new Set() });
  t.renderQueue();
  assert.ok(!host.innerHTML.includes('class="eh"'));
  assert.ok(!host.innerHTML.includes("data-epic"));
  assert.ok(!host.innerHTML.includes(" in1"));
});

test("[queue] epic slugs are escaped in headers", () => {
  const { t, host } = boardSandbox({
    queueFilter: "all", queue: [], closedIssues: [], epicGroup: true, epicCollapsed: new Set(),
    issues: [{ repo: "a", number: 3, title: "x", state: "open", labels: ["epic:<x>"] }],
  });
  t.renderQueue();
  assert.ok(host.innerHTML.includes("epic:&lt;x&gt;") && !host.innerHTML.includes("epic:<x>"));
});

// ---- #5: Web Push alerts opt-in (drover#10) ----
const push = await import(new URL("../dist/push.js", import.meta.url).href);

function pushRig({ subscribed = false, enabled = true, perm = "granted", grant = "granted", failOn = null } = {}) {
  const log = [];
  const key = Buffer.from(Uint8Array.from({ length: 65 }, (_, i) => i + 190)).toString("base64url");
  let sub = null;
  const mkSub = (endpoint) => ({
    endpoint,
    toJSON: () => ({ endpoint, expirationTime: null, keys: { p256dh: "P", auth: "A" } }),
    unsubscribe: async () => { log.push(["unsubscribe", endpoint]); sub = null; return true; },
  });
  if (subscribed) sub = mkSub("https://push.example/dev1");
  const pushManager = {
    getSubscription: async () => sub,
    subscribe: async (o) => { log.push(["subscribe", o.userVisibleOnly, [...o.applicationServerKey]]); sub = mkSub("https://push.example/new"); return sub; },
  };
  let registered = subscribed;
  const nav = {
    userAgent: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X)",
    serviceWorker: {
      register: async (u) => { log.push(["register", u]); registered = true; return { pushManager }; },
      getRegistration: async () => (registered ? { pushManager } : undefined),
    },
  };
  const api = async (p, o = {}) => {
    log.push(["api", o.method || "GET", p, o.body ? JSON.parse(o.body) : undefined]);
    if (failOn && o.method === failOn) throw new Error("boom");
    if (p.endsWith("/vapid-key")) return { key, enabled };
    if (o.method === "POST") return { subscribed: true, enabled };
    return { removed: true };
  };
  const Notification = { permission: perm, requestPermission: async () => { log.push(["perm"]); return grant; } };
  return { deps: { nav, api, Notification }, log, keyBytes: [...Buffer.from(key, "base64url")] };
}

test("push: supported only with a service worker and PushManager", () => {
  assert.equal(push.pushSupported({ navigator: { serviceWorker: {} }, PushManager: function () {} }), true);
  assert.equal(push.pushSupported({ navigator: { serviceWorker: {} } }), false, "iOS Safari outside a PWA");
  assert.equal(push.pushSupported({ navigator: {}, PushManager: function () {} }), false);
});

test("push: base64url VAPID key decodes to the raw bytes", () => {
  const raw = Uint8Array.from({ length: 65 }, (_, i) => (i * 37) & 255);
  assert.deepEqual([...push.b64urlToBytes(Buffer.from(raw).toString("base64url"))], [...raw]);
});

test("push on: register /sw.js, fetch the key, subscribe, POST toJSON() + label", async () => {
  const { deps, log, keyBytes } = pushRig();
  assert.deepEqual(await push.enablePush(deps), { on: true, enabled: true });
  assert.deepEqual(log.map((l) => l.slice(0, 3)), [
    ["register", "/sw.js"],
    ["api", "GET", "/api/v1/push/vapid-key"],
    ["subscribe", true, keyBytes],
    ["api", "POST", "/api/v1/push/subscribe"],
  ]);
  assert.deepEqual(log[3][3], {
    endpoint: "https://push.example/new", expirationTime: null, keys: { p256dh: "P", auth: "A" }, label: "iPhone", actor: "ui",
  });
});

test("push on: asks notification permission first and stops when denied", async () => {
  const ok = pushRig({ perm: "default" });
  await push.enablePush(ok.deps);
  assert.deepEqual(ok.log[0], ["perm"]);
  const no = pushRig({ perm: "default", grant: "denied" });
  await assert.rejects(push.enablePush(no.deps), /blocked/);
  assert.deepEqual(no.log, [["perm"]], "nothing registered or subscribed after a denial");
});

test("push off: DELETE with the endpoint, then unsubscribe", async () => {
  const { deps, log } = pushRig({ subscribed: true });
  assert.deepEqual(await push.disablePush(deps), { on: false });
  assert.deepEqual(log, [
    ["api", "DELETE", "/api/v1/push/subscribe", { endpoint: "https://push.example/dev1", actor: "ui" }],
    ["unsubscribe", "https://push.example/dev1"],
  ]);
});

test("push off: a failed DELETE keeps the browser subscribed so status still reads on", async () => {
  const { deps, log } = pushRig({ subscribed: true, failOn: "DELETE" });
  await assert.rejects(push.disablePush(deps), /boom/);
  assert.ok(!log.some((l) => l[0] === "unsubscribe"), "browser dropped its subscription after the server refused");
  assert.equal((await push.pushStatus(deps)).on, true);
});

test("push on: a failed POST drops the new subscription so status reads off", async () => {
  const { deps, log } = pushRig({ failOn: "POST" });
  await assert.rejects(push.enablePush(deps), /boom/);
  assert.deepEqual(log.at(-1), ["unsubscribe", "https://push.example/new"]);
  assert.equal((await push.pushStatus(deps)).on, false);
});

test("push on: a failed POST keeps a subscription that already existed", async () => {
  const { deps, log } = pushRig({ subscribed: true, failOn: "POST" });
  await assert.rejects(push.enablePush(deps), /boom/);
  assert.ok(!log.some((l) => l[0] === "unsubscribe"), "pre-existing subscription was dropped");
});

test("settings alerts row re-reads push status after a failed flip", () => {
  const row = slice(appSrc, "function bindPushRow(", "async function toggleRepoPause(");
  const fail = row.slice(row.indexOf("catch (e)"));
  assert.ok(fail.indexOf("pushStatus(deps)") !== -1 && fail.indexOf("pushStatus(deps)") < fail.indexOf("showToast"), "error path does not re-read state");
});

test("index.html cache-busts app.js past the pre-push version", () => {
  const html = fs.readFileSync(new URL("../dist/index.html", import.meta.url), "utf8");
  const v = Number((html.match(/\/app\.js\?v=(\d+)/) || [])[1]);
  assert.ok(v >= 13, `app.js?v=${v}: bump it when app.js changes`);
});

test("push status reads getSubscription and the server's enabled flag", async () => {
  assert.deepEqual(await push.pushStatus(pushRig({ subscribed: true, enabled: false }).deps), { on: true, enabled: false });
  assert.deepEqual(await push.pushStatus(pushRig().deps), { on: false, enabled: true });
  assert.equal(push.pushLabel({ on: true, enabled: true }), "● on");
  assert.equal(push.pushLabel({ on: true, enabled: false }), "saved · server off");
  assert.equal(push.pushLabel({ on: false, enabled: true }), "off");
});

test("push: device label names the platform", () => {
  assert.equal(push.deviceLabel("Mozilla/5.0 (Linux; Android 15)"), "Android");
  assert.equal(push.deviceLabel("Mozilla/5.0 (Macintosh; Intel Mac OS X 15_0)"), "Mac");
  assert.equal(push.deviceLabel(""), "browser");
});

test("settings sheet shows the alerts row only when push is supported", () => {
  const sheet = slice(appSrc, "function openSettingsSheet(", "async function toggleRepoPause(");
  assert.ok(sheet.includes("pushSupported(window) ?"), "row not gated on PushManager");
  assert.ok(sheet.includes('<p class="sh">alerts</p>') && sheet.includes('class="row tap" data-push-toggle'), "alerts row missing");
  assert.ok(appSrc.includes("from '/push.js"), "push.js import missing");
});
