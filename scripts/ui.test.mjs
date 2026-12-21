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
    "function renderJobs(",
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
        "\nexport { TABS, MOMENT_MS, queueMoment, laneMoment, momentSnapshot, diffMoments, eventMoments, uniqueMoments, keyAction, isActiveQueueItem, activeQueueItems, pickQueueEntry, queueMapByKey, queuedKeySet, issueSheetActions, repoOrder, toTopOrder, parseBlockers, maxRoundsFor, roundInfo, parseGates, fmtSecs, latestChecks, anvilUiUrl, eventDrawerKind, extractVerdict, isActiveLane, heavySlots, shedAccounts, shedAccountGroups, providerShort, providerTitle, quotaTone, fmtResetIn, paceLeftPct, hostHealth, sceneOpenAt, epicOf, epicSegments, epicProgress, blockedInfo, blockedText, blockedHtml, dagLayout, dagNeighbors, dagShown, dagGeom, dagWidth, dagPath, dagSvg, DAG, DAG_TIGHT, gatePills, checksChip, ciStatus, workflowSteps, loopInfo, BOARD_EVENTS, EVENT_PAGE, EVENT_LIMIT_MAX, EVENT_KINDS, eventsUrl, oldestSeq, pageHonours, mergeEvents, foldLive, FLEET_OPS, JOB_RUN_HOLD_MS, isJobLaneLive, hasLiveJobLane, savedJobStatus, normalizeJobsPayload, fmtCadence, fmtCompactDur, jobTiming, effectiveJobStatus, jobToneTag, fmtMetricValue, metricTrend, jobOpenIssue, groupJobsByRepo, opsSummary, jobEventsFor, parseGapScope, parseGapIssue, normalizeGap, setupFromEvents, normalizeSetup, filterSetupGroups, DONE_WINDOWS, normalizeDoneHours, doneWindowLabel, fmtAge, fmtTokS, fmtBytes, laneTelemetry, normalizeLaneRole, parseJobLaneName, parseIssueLaneName, lookupLaneIssueTitle, laneDisplay, recentDoneItems, filterBacklogIssues, verdictBodyMatches, issueVerdicts, statusQueueItems, isPrDraft, normalizeExternalPr, collectExternalAndDraftPrs, tallyExternalPrs, repoPrCounts, prCountParts, markPrReadyPath, adoptPrPayload };",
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

test("keyboard: 1-4 tabs, s scene, / filter, Esc close; ignored while typing or with modifiers", () => {
  assert.deepEqual(pure.keyAction({ key: "1" }), { type: "tab", tab: "queue" });
  assert.deepEqual(pure.keyAction({ key: "2" }), { type: "tab", tab: "events" });
  assert.deepEqual(pure.keyAction({ key: "3" }), { type: "tab", tab: "lanes" });
  assert.deepEqual(pure.keyAction({ key: "4" }), { type: "tab", tab: "jobs" });
  assert.equal(pure.keyAction({ key: "5" }), null, "no fifth tab (threads stays removed)");
  assert.deepEqual(pure.keyAction({ key: "s" }), { type: "scene" });
  assert.deepEqual(pure.keyAction({ key: "/" }), { type: "filter" });
  assert.deepEqual(pure.keyAction({ key: "Escape" }), { type: "escape" });
  for (const key of ["1", "4", "s", "/"]) assert.equal(pure.keyAction({ key, typing: true }), null, `typing ${key}`);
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
    "act('top')",
    "act(parked ? 'unpark' : 'park')",
    "act('blockers', { blockers: parseBlockers(blk.value, it.number) })",
    "act('remove')",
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
  const code = slice(appSrc, "function esc(", "function relAge(") +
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

// ---- #10: gatekeeper breakdown, round N/M, anvil-ui links, heavy slots + Shed accounts ----
const GK_FAIL = [
  "gatekeeper 1.15.0 · legs core local · base 53ae8b4dfe5c · 3 files changed · host lane · cache reads [\"host\"] writes [\"host\"]",
  "ok    core/docs            0.0s /   10s",
  "      docs: 2 files, 0 findings",
  "skip  core/duplication                     every changed file matches [scope] ignore",
  "FAIL  core/hygiene         0.4s /    5s",
  "      $ check hygiene",
  "      log: target/gatekeeper/core-hygiene.log   rerun: ./.gatekeeper/run check --gate core/hygiene",
  "cached core/rules        (0.0s) /    5s   lane run at 4cbd26b",
  "FAIL  local/ui-checks      2.1s /   60s",
  "1 failed: core/hygiene, local/ui-checks · 1 of 5 gates cached · ran 2.5s · saved 0.0s (0 %) · 0 rechecked, 0 differed · 0 refused · setup 0.8s",
].join("\n");
const GK_PASS = ["ok    core/docs   0.2s /  10s", "cached core/rules (1.0s) / 5s", "skip  core/pin  every changed file", "ok    local/ui-checks  1.3s / 60s", "4 gates passed · setup 0.5s"].join("\n");

test("parseGates reads gatekeeper result lines and the closing summary", () => {
  const f = pure.parseGates(GK_FAIL);
  assert.deepEqual(f.failedNames, ["core/hygiene", "local/ui-checks"]);
  assert.equal(f.total, 5);
  assert.equal(f.failed, 2);
  assert.equal(f.skipped, 1);
  assert.equal(f.passed, 2);
  assert.equal(f.secs, 2.5, "summary `ran` wins");
  assert.equal(f.cacheHit, 20);
  assert.deepEqual(f.gates.map((g) => `${g.status}:${g.id}`), ["pass:core/docs", "skip:core/duplication", "fail:core/hygiene", "pass:core/rules", "fail:local/ui-checks"]);

  const p = pure.parseGates(GK_PASS);
  assert.deepEqual([p.total, p.passed, p.failed, p.skipped, p.cacheHit], [4, 3, 0, 1, 25]);
  assert.equal(p.secs.toFixed(1), "1.5", "no `ran`: sums the gates that ran, not cached ones");

  // tail cut the per-gate lines: the summary still names the failures
  const cut = pure.parseGates("1 failed: core/x · setup 0.1s");
  assert.deepEqual([cut.failedNames, cut.total], [["core/x"], 0]);
  const none = pure.parseGates("npm test\n3 passing");
  assert.deepEqual([none.total, none.failed, none.cacheHit, none.secs], [0, 0, null, null]);
  assert.equal(pure.parseGates(undefined).total, 0);
  assert.deepEqual([pure.fmtSecs(0.84), pure.fmtSecs(42.4), pure.fmtSecs(185), pure.fmtSecs("x")], ["0.8s", "42s", "3m 05s", ""]);
});

test("latestChecks picks the newest checks event for the issue", () => {
  const evs = [
    { seq: 1, kind: "checks-fail", repo: "r", issue: 4 },
    { seq: 3, kind: "checks-pass", repo: "r", issue: 4 },
    { seq: 9, kind: "verdict", repo: "r", issue: 4 },
    { seq: 7, kind: "checks-fail", repo: "r", issue: 5 },
    { seq: 8, kind: "checks-fail", repo: "q", issue: 4 },
  ];
  assert.equal(pure.latestChecks(evs, "r", 4).seq, 3);
  assert.equal(pure.latestChecks(evs, "r", "5").seq, 7);
  assert.equal(pure.latestChecks(evs, "r", 6), null);
});

test("round N/M: in-progress entries only, max_rounds from entry, repo, fleet, else drover's default", () => {
  const st = { max_rounds: 5, repos: [{ name: "a", max_rounds: 4 }] };
  assert.deepEqual({ ...pure.roundInfo({ repo: "a", stage: "fix", round: 2 }, st) }, { n: 2, max: 4, out: false });
  assert.deepEqual({ ...pure.roundInfo({ repo: "a", stage: "waiting-ask", round: 4, max_rounds: 4 }, st) }, { n: 4, max: 4, out: true });
  assert.equal(pure.maxRoundsFor({ repo: "b" }, st), 5);
  assert.equal(pure.maxRoundsFor({ repo: "b" }, {}), 3);
  assert.equal(pure.maxRoundsFor({ repo: "b", max_rounds: "x" }, null), 3);
  assert.deepEqual({ ...pure.roundInfo({ repo: "b", stage: "impl" }, null) }, { n: 0, max: 3, out: false });
  assert.equal(pure.roundInfo({ repo: "a", stage: "queued", round: 1 }, st), null);
  assert.equal(pure.roundInfo({ repo: "a", stage: "parked", round: 1 }, st), null);
  assert.equal(pure.roundInfo(null, st), null);
});

test("anvilUiUrl maps drover's anvil API URLs onto anvil-ui routes on :3443", () => {
  const api = "http://127.0.0.1:7781/api/v1/repos/drover-ui/pulls/14";
  assert.equal(pure.anvilUiUrl("pulls", "drover-ui", 14, { url: api, pageHost: "mini.tail.ts.net" }), "https://mini.tail.ts.net:3443/drover-ui/pulls/14");
  assert.equal(pure.anvilUiUrl("issues", "drover-ui", 10, { url: "http://forge.lan:7781/api/v1/repos/drover-ui/issues/10" }), "https://forge.lan:3443/drover-ui/issues/10");
  // drover's web_url pointing at the forge's :3443 API (the live fleet config)
  assert.equal(pure.anvilUiUrl("pulls", "drover-ui", 15, { url: "https://mini.tail.ts.net:3443/api/v1/repos/drover-ui/pulls/15" }), "https://mini.tail.ts.net:3443/drover-ui/pulls/15");
  assert.equal(pure.anvilUiUrl("pulls", "x", 2, { provider: "anvil", slug: "owner/drover", pageHost: "h" }), "https://h:3443/drover/pulls/2");
  assert.equal(pure.anvilUiUrl("pulls", "x", 2, { provider: "anvil" }), "https://localhost:3443/x/pulls/2");
  assert.equal(pure.anvilUiUrl("pulls", "r", 3, { url: api, base: "https://forge.example:3443/" }), "https://forge.example:3443/drover-ui/pulls/3", "drover.anvilUi base overrides the origin");
  assert.equal(pure.anvilUiUrl("issues", "r", 3, { url: "https://mini:3443/r/issues/3" }), "https://mini:3443/r/issues/3", "already an anvil-ui URL");
  assert.equal(pure.anvilUiUrl("pulls", "r", 3, { url: "https://github.com/o/r/pull/3" }), "https://github.com/o/r/pull/3", "other forges pass through");
  assert.equal(pure.anvilUiUrl("pulls", "r", 3, { url: "javascript:alert(1)" }), "", "non-http URLs are dropped");
  assert.equal(pure.anvilUiUrl("pulls", "r", 0, { provider: "anvil" }), "");
  assert.equal(pure.anvilUiUrl("tree", "r", 3, { provider: "anvil" }), "");
  assert.equal(pure.anvilUiUrl("pulls", "a b", 3, { provider: "anvil", pageHost: "h" }), "https://h:3443/a%20b/pulls/3");
});

test("heavySlots and shedAccounts read /api/v1/status and stay null/empty when absent", () => {
  assert.equal(pure.heavySlots({ repos: [{ name: "a" }] }), null);
  assert.deepEqual({ ...pure.heavySlots({ heavy: { active: 2, max: 2 } }), repos: [], holders: [] }, { active: 2, max: 2, full: true, repos: [], holders: [] });
  const h = pure.heavySlots({ max_heavy: 2, repos: [{ name: "a", heavy: true, in_flight: 1 }, { name: "b", in_flight: 3 }] });
  assert.deepEqual([h.active, h.max, h.full, [...h.repos]], [1, 2, false, ["a"]]);
  assert.deepEqual([pure.heavySlots({ heavy_active: 1 }).max], [null]);

  assert.deepEqual(pure.shedAccounts({}), []);
  const a = pure.shedAccounts({ accounts: [{ name: "claude", state: "ok", lanes: 2 }, { id: "codex", status: "rate-limited" }, { name: "x", state: "expired" }, "bare", { state: "ok" }] });
  assert.deepEqual(a.map((x) => `${x.name}:${x.tone}`), ["claude:ok", "codex:warn", "x:bad", "bare:"]);
  assert.equal(pure.shedAccounts({ shed_accounts: [{ name: "s" }] })[0].name, "s");
});

function sheetSandbox(st = {}) {
  const b = boardSandbox(st);
  vm.runInContext(
    slice(appSrc, "function relAge(", "function dayBucket(") +
      "globalThis.__g = { gatesHtml, hostStripHtml, hostSheetHtml, setupBadgeHtml, setupSummaryHtml, setupSheetHtml, repoCapsHtml, prInlineHtml, roundTag, askRoundTag, stepperHtml, ciChipHtml, laneHeadHtml, laneRoleBadge, laneStageRoleHtml, laneMetaHtml, laneSheetHeaderHtml, doneSectionHtml, repoPrChipHintHtml, queuePrHeaderPillHtml, externalPrsSectionHtml, verdictsHtml, backlogListHtml };",
    b.ctx,
  );
  return { ...b, g: b.ctx.__g };
}

test("gate breakdown card shows counts, failed gate names, duration, cache hit and an expandable tail", () => {
  const { g } = sheetSandbox();
  const ev = { seq: 2, kind: "checks-fail", repo: "r", issue: 4, ts: Math.floor(Date.now() / 1000) - 60, data: { pr: 9, head_sha: "abcdef1234", tail: GK_FAIL + "\n<script>" } };
  const html = g.gatesHtml(ev);
  assert.match(html, /data-gates="fail"/);
  assert.match(html, /gatekeeper · checks fail · PR #9/);
  assert.match(html, /data-gate-stats>2\/4 passed · 2 failed · 1 skipped · 2\.5s · cache 20% · @abcdef1 · 1m ago</);
  assert.match(html, /data-gate-pills><span class="lbl bad" data-gate="fail">✗ core\/hygiene 0\.4s<\/span> <span class="lbl bad" data-gate="fail">✗ local\/ui-checks 2\.1s<\/span> <span class="lbl ok" data-gate="ok">core\/docs 0\.0s<\/span> <span class="lbl" data-gate="cached">core\/rules cached<\/span> <span class="lbl skip" data-gate="skip">core\/duplication skip<\/span>/);
  assert.match(html, /<details class="gk-log"><summary>log tail \(11 lines\)<\/summary><pre>gatekeeper 1\.15\.0/);
  assert.ok(html.includes("&lt;script&gt;") && !html.includes("<script>"), "tail escaped");
  assert.match(g.gatesHtml({ kind: "checks-pass", data: { tail: GK_PASS } }), /data-gates="pass"[\s\S]*3\/3 passed · 0 failed · 1 skipped/);
  assert.equal(g.gatesHtml(null), "");
  assert.ok(!g.gatesHtml({ kind: "checks-pass", data: {} }).includes("gk-log"), "no tail, no log section");
});

test("queue rows show round N/M, an anvil-ui PR link, head SHA, checks and verdict badges", () => {
  const { t, host } = sheetSandbox({
    status: { repos: [{ name: "a", provider: "anvil", slug: "a", web_url: "http://127.0.0.1:7781/api/v1/repos/a", max_rounds: 3 }], open_asks: [] },
    queueFilter: "queued",
    queue: [
      { repo: "a", issue: 4, stage: "fix", round: 2, pr_number: 9, pr_url: "http://127.0.0.1:7781/api/v1/repos/a/pulls/9", head_sha: "abcdef1234", last_verdict: "FAIL: tests" },
      { repo: "a", issue: 5, stage: "waiting-ask", round: 3 },
      { repo: "a", issue: 6, stage: "queued", round: 1 },
    ],
    events: [{ seq: 1, kind: "checks-pass", repo: "a", issue: 4, data: { head_sha: "abcdef1234" } }],
  });
  t.renderQueue();
  const row = (n) => host.innerHTML.split(`data-issue-num="${n}"`)[1].split("data-issue-num=")[0];
  assert.match(row(4), /data-round="2\/3">round 2\/3</);
  assert.match(row(4), /<a class="lnk" href="https:\/\/localhost:3443\/a\/pulls\/9" target="_blank" rel="noopener" data-pr-link>PR #9<\/a>/);
  assert.match(row(4), /data-head-sha title="abcdef1234">@abcdef1</);
  assert.match(row(4), /class="lbl ok" data-checks="pass">checks ✓</, "no gate lines in the tail: plain chip");
  assert.match(row(4), /data-verdict="fail"/);
  assert.match(row(5), /class="lbl paused" data-round="3\/3">round 3\/3</, "escalated row warns");
  assert.ok(!row(6).includes("data-round"), "queued rows have no round");
  for (const n of [4, 5, 6]) {
    assert.ok(!/row-act|data-q-act|<button/.test(row(n)), `queued row ${n} carries no inline action buttons`);
  }
});

test("checks for an older head are not shown as the PR's status", () => {
  const { g } = sheetSandbox({ events: [{ seq: 1, kind: "checks-fail", repo: "a", issue: 4, data: { head_sha: "old" } }] });
  assert.ok(!g.prInlineHtml({ repo: "a", issue: 4, pr_number: 9, head_sha: "new" }).includes("data-checks"));
  assert.match(g.prInlineHtml({ repo: "a", issue: 4, pr_number: 9 }), /<span class="lbl">PR #9<\/span>/, "no anvil repo: plain PR label");
  assert.equal(g.prInlineHtml({ repo: "a", issue: 4 }), "");
});

test("ask cards carry the issue's round N/M", () => {
  const { t, ctx } = askSandbox();
  ctx.state.queue = [{ repo: "drover-ui", issue: 2, stage: "waiting-ask", round: 3 }];
  assert.match(t.askCardHtml(ASK), /<span class="tag needs">decision<\/span> <span class="lbl paused" data-round="3\/3">round 3\/3<\/span>/);
  const s2 = approvalSandbox();
  s2.ctx.state.queue = [{ repo: "drover-ui", issue: 11, stage: "design", round: 0 }];
  assert.match(s2.t.askCardHtml(DESIGN), /data-round="0\/3"/);
  assert.ok(!t.askCardHtml({ ...ASK, issue: null }).includes("data-round"));
});

test("heavySlots names each slot's holder: reported holders, else active lanes of heavy repos", () => {
  const told = pure.heavySlots({ heavy: { max: 2, holders: [{ repo: "cooee", issue: 1, lane: "l1" }, "bare"] } });
  assert.deepEqual([told.active, told.max, told.holders.map((x) => `${x.repo}#${x.issue}:${x.lane}`)], [2, 2, ["cooee#1:l1", "bare#null:"]]);
  assert.deepEqual(pure.heavySlots({ heavy_slots: [{ repo: "x", number: 3 }], max_heavy: 1 }).holders.map((x) => x.issue), [3]);
  const s = {
    max_heavy: 2,
    repos: [{ name: "cooee", heavy: true, in_flight: 1 }, { name: "ui", in_flight: 2 }],
    active_lanes: [{ repo: "cooee", issue: 1, name: "c1", state: "running" }, { repo: "cooee", issue: 2, name: "c2", state: "dead" }, { repo: "cooee", issue: 1, name: "c1-rev", role: "rev", state: "running" }, { repo: "ui", issue: 4, name: "u4" }],
  };
  const h = pure.heavySlots(s);
  assert.deepEqual([h.active, h.max, h.holders.map((x) => `${x.repo}#${x.issue}`)], [1, 2, ["cooee#1"]]);
  assert.deepEqual(pure.heavySlots(s, []).holders, [], "explicit lanes win over the status's");
});

test("shedAccounts reads Shed records: provider/name, 7d usage, active, rate-limited and signed-out", () => {
  const a = pure.shedAccounts({ accounts: [
    { provider: "claude", name: "guyjrt", flow: { state: "signed_in" }, usage: { windows: [{ id: "5h", used_pct: 90 }, { id: "7d", used_pct: 43 }] }, preferred: true },
    { provider: "claude", name: "work", flow: { state: "at_limit" }, usage: { windows: [{ id: "7d", used_pct: 100 }] } },
    { provider: "codex", name: "default", flow: { state: "signed_out" } },
    { name: "flat", state: "ok", used_7d: "120%", active: false, preferred: true },
  ] });
  assert.deepEqual(a.map((x) => [x.name, x.used7d, x.active, x.rateLimited, x.signedOut, x.tone]), [
    ["claude/guyjrt", 43, true, false, false, "ok"],
    ["claude/work", 100, false, true, false, "warn"],
    ["codex/default", null, false, false, true, "bad"],
    ["flat", 100, false, false, false, "ok"],
  ]);
});

test("hostHealth reads host name, scalar host facts and backup state; null when absent", () => {
  assert.equal(pure.hostHealth({}), null);
  assert.deepEqual(pure.hostHealth({ host: "mini" }), { name: "mini", facts: [], backup: null });
  const h = pure.hostHealth({ host: { name: "mini", load_avg: 1.5, disk_free: "40G", nested: {}, backup: { ok: false, last_at: 100, error: "r2 403" } } });
  assert.deepEqual([h.name, h.facts, h.backup], ["mini", [["load avg", "1.5"], ["disk free", "40G"]], { state: "failing", at: 100, error: "r2 403", tone: "bad" }]);
  assert.equal(pure.hostHealth({ backup: "streaming" }).backup.tone, "ok");
  assert.equal(pure.hostHealth({ backup: { state: "stale" } }).backup.tone, "bad");
});

const FULL_STATUS = {
  host: { name: "mini", uptime: "3d" },
  backup: { state: "streaming", last_at: Math.floor(Date.now() / 1000) - 120 },
  heavy: { max: 2, holders: [{ repo: "cooee", issue: 1, lane: "cooee-1" }] },
  accounts: [
    { provider: "claude", name: "guyjrt", flow: { state: "signed_in" }, usage: { windows: [{ id: "7d", used_pct: 43 }] }, preferred: true },
    { provider: "claude", name: "<w>", flow: { state: "at_limit" }, usage: { windows: [{ id: "7d", used_pct: 95 }] } },
    { provider: "codex", name: "default", flow: { state: "signed_out" } },
  ],
  repos: [
    { name: "a", provider: "anvil", integration: "staging", in_flight: 1, effective_cap: 1, configured_cap: 2, queued: 0, heavy: true, recovery_active: true },
    { name: "b", provider: "anvil", integration: "main", in_flight: 0, effective_cap: 2, configured_cap: 2, queued: 0, auto_recovery: false },
  ],
  open_asks: [],
};

test("lanes tab leads with a one-line host strip: heavy slots with holders, provider % left and chevron", () => {
  const { g, t, host } = sheetSandbox({ status: FULL_STATUS });
  assert.equal(g.hostStripHtml({ repos: [], open_asks: [] }), "", "nothing reported, no strip");
  t.renderLanes();
  const strip = host.innerHTML.split("data-hoststrip")[1].split("</button>")[0];
  assert.ok(host.innerHTML.indexOf("data-hoststrip") < host.innerHTML.indexOf("data-lane-group") || !host.innerHTML.includes("data-lane-group"));
  assert.ok(!strip.includes("\n"), "one line");
  assert.match(strip, /data-strip-host>mini</);
  assert.match(strip, /data-strip-heavy>heavy 1\/2 \(cooee#1\)</);
  assert.match(strip, /class="g" data-strip-provider="claude" data-strip-left="57">claude 57%</);
  assert.match(strip, /<i class="hs-go" aria-hidden="true">▸<\/i>/);
  assert.ok(!strip.includes("codex"), "all-signed-out provider omitted from compact strip when others are signed in");
  assert.ok(!strip.includes("data-strip-backup"), "healthy backup stays out of the strip");
  assert.equal((host.innerHTML.match(/data-hoststrip/g) || []).length, 1);
  const repoRow = (n) => host.innerHTML.split(`data-repo-jump="${n}"`)[1].split("data-repo-jump=")[0];
  assert.match(repoRow("a"), /1\/1 in flight/);
  assert.match(repoRow("a"), /data-cap>cap 1\/2</);
  assert.match(repoRow("a"), /data-repo-heavy/);
  assert.match(repoRow("a"), /data-recovery="active">recovering</);
  assert.match(repoRow("b"), /data-recovery="off">auto-recovery off</);
  assert.ok(!repoRow("b").includes("data-cap"));
  t.renderQueue();
  assert.match(host.innerHTML, /data-hoststrip/, "queue tab shows the strip too");
});

test("host strip adapts to partial status: heavy only, flat accounts, a failing backup, escaped names", () => {
  const { g } = sheetSandbox();
  const heavyOnly = g.hostStripHtml({ max_heavy: 2, heavy_active: 2 });
  assert.match(heavyOnly, /class="a" data-strip-heavy>heavy 2\/2</, "full slots warn");
  assert.ok(!heavyOnly.includes("data-strip-provider") && !heavyOnly.includes("data-strip-host"));
  const one = g.hostStripHtml({ accounts: [{ name: "<x>", state: "rate-limited" }] });
  assert.match(one, /class="a" data-strip-provider="&lt;x&gt;">&lt;x&gt; limited</);
  assert.ok(!one.includes("<x>"));
  assert.match(g.hostStripHtml({ accounts: ["a", "b"] }), /data-strip-provider="a">a<\/span><span class="m"> · <\/span><span data-strip-provider="b">b</);
  assert.match(g.hostStripHtml({ backup: { state: "<failed>" } }), /class="r" data-strip-backup>backup &lt;failed&gt;</);
});

test("limits & barn sheet renders provider quota cards, collapsed signed-out rows, heavy slots and host/backup", () => {
  const { g } = sheetSandbox();
  const html = g.hostSheetHtml(FULL_STATUS);
  assert.ok(html.indexOf("data-sheet-limits") < html.indexOf("data-sheet-heavy"), "provider limits precede heavy slots");
  assert.ok(html.indexOf("data-sheet-heavy") < html.indexOf("data-sheet-host"), "heavy slots precede host/backup");
  assert.match(html, /data-sheet-host[\s\S]*<b>mini<\/b>[\s\S]*uptime 3d/);
  assert.match(html, /data-backup="ok"[\s\S]*streaming · 2m ago/);
  assert.match(html, /heavy slots 1\/2/);
  assert.match(html, /data-heavy-slot="1"[\s\S]*slot 1 · cooee#1 <span class="m">· cooee-1<\/span>[\s\S]*held/);
  assert.match(html, /data-heavy-slot="2"[\s\S]*slot 2 · <span class="m">free<\/span>/);
  assert.match(html, /data-lim-provider="claude"[\s\S]*<b>Claude<\/b>[\s\S]*data-lim-summary="57">57% left</);
  const acct = (n) => html.split(`data-acct="${n}"`)[1].split("data-acct=")[0];
  assert.match(acct("claude/guyjrt"), /data-acct-active>\* active</);
  assert.match(acct("claude/guyjrt"), /class="lim-fill g" style="width:57%"/);
  assert.match(acct("claude/&lt;w&gt;"), /data-acct-limited>rate-limited</);
  assert.match(acct("claude/&lt;w&gt;"), /class="lim-fill r" style="width:5%"/);
  assert.match(html, /<details class="lim-out" data-lim-signed-out><summary><span class="lim-tw">▸<\/span> signed out \(1\)<\/summary>/);
  assert.match(acct("codex/default"), /data-acct-out>signed out</);
  assert.ok(!html.includes("<w>"), "account names escaped");
  assert.match(g.hostSheetHtml({}), /drover reports no host/);
  assert.match(g.hostSheetHtml({ heavy_active: 1 }), /slot 1 · <span class="m">in use<\/span>/, "count without holders");
});

test("the host strip and Settings [limits] button both open the Limits & Barn sheet", () => {
  assert.ok(appSrc.includes("document.querySelectorAll('[data-hoststrip]').forEach((b) => b.addEventListener('click', () => openHostSheet()))"));
  assert.ok(appSrc.includes("openSheet('limits & barn', hostSheetHtml(state.status))"));
  const lanes = slice(appSrc, "function renderLanes(", "function openSheet(");
  const queue = slice(appSrc, "function renderQueue(", "function classifyEvent(");
  assert.ok(lanes.includes("bindHostStrip();") && queue.includes("bindHostStrip();"));
  assert.ok(!appSrc.includes("hostBarHtml"), "old multi-chip bar removed");
});

test("issue and event sheets wire the gate breakdown and anvil-ui issue link; row links skip the sheet", () => {
  for (const s of [
    "${gatesHtml(checks)}",
    "loadIssueGates(root.querySelector('[data-gates-host]'), it.repo, it.number)",
    "anvilLink('issues', it.repo, it.number, q?.issue_url || it.url)",
    "if (cat === 'checks-pass') return gatesHtml(ev);",
    "e.target.closest('a[href]')) return;",
  ]) assert.ok(appSrc.includes(s), `missing ${s}`);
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

// ---- #36: active-repo pill counts the repo's queue, not its open issues ----
test("[queue] active-repo pill shows in_flight/cap · non-merged queue items, not open issues", () => {
  const repos = [
    { name: "a", paused: false, in_flight: 1, configured_cap: 4, queued: 2 },
    { name: "b", paused: false, in_flight: 0, configured_cap: 2, queued: 0 },
  ];
  const issues = Array.from({ length: 9 }, (_, i) => ({ repo: "a", number: 100 + i, title: "x", state: "open", labels: [] }));
  const queue = [
    { repo: "a", issue: 100, stage: "queued", position: 1 },
    { repo: "a", issue: 101, stage: "queued", position: 2 },
    { repo: "a", issue: 102, stage: "implementing", position: 3 },
    { repo: "a", issue: 103, stage: "merged", position: 4 },
  ];
  const { t, host } = boardSandbox({ status: { repos, open_asks: [] }, issues, queue });
  t.renderQueue();
  const h = host.innerHTML;
  assert.ok(h.includes('data-active-repo="a"><span>● a 1/4 · 3</span>'), "3 non-merged queue items, not 9 open issues");
  assert.ok(h.includes('data-active-repo="b"><span>● b 0/2 · 0</span>'), "repo with nothing queued shows 0");
});

// ---- #5: Web Push alerts opt-in (drover#10) ----
const push = await import(new URL("../dist/push.js", import.meta.url).href);

function pushRig({ subscribed = false, enabled = true, perm = "granted", grant = "granted", failOn = null, keyFails = false, firstVisit = false } = {}) {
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
      register: async (u) => {
        log.push(["register", u]);
        registered = true;
        if (!firstVisit) return { active: {}, pushManager };
        // First visit: the worker is still installing; subscribe() would reject until it activates.
        const ls = [];
        const sw = { state: "installing", addEventListener: (t, f) => ls.push(f), removeEventListener() {} };
        const reg = { active: null, installing: sw, pushManager };
        pushManager.subscribe = async (o) => {
          if (!reg.active) throw new Error("no active service worker");
          log.push(["subscribe", o.userVisibleOnly, [...o.applicationServerKey]]); sub = mkSub("https://push.example/new"); return sub;
        };
        setTimeout(() => { sw.state = "activated"; reg.active = sw; log.push(["activated"]); ls.forEach((f) => f()); }, 5);
        return reg;
      },
      getRegistration: async () => (registered ? { pushManager } : undefined),
    },
  };
  const api = async (p, o = {}) => {
    log.push(["api", o.method || "GET", p, o.body ? JSON.parse(o.body) : undefined]);
    if (failOn && o.method === failOn) throw new Error("boom");
    if (p.endsWith("/vapid-key")) { if (keyFails) throw new Error("key lookup down"); return { key, enabled }; }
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
  assert.ok(v >= 18, `app.js?v=${v}: bump it when app.js changes`);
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

// ---- #22: Scene pages active repos only by default; rich lane transcript rendering ----
const sceneSrc22 = fs.readFileSync(path.join(process.cwd(), "dist/scene.js"), "utf8");
function sceneSandbox(store = {}) {
  const ctx = {
    localStorage: { getItem: (k) => (k in store ? store[k] : null), setItem: (k, v) => { store[k] = String(v); } },
    String, Number, Object,
  };
  vm.createContext(ctx);
  const code = slice(sceneSrc22, "// Which repos the switcher", "let on = false;") +
    slice(sceneSrc22, "function orderedRepos(", "function lookStyle(") +
    "globalThis.__t = { orderedRepos, repoModePill, activeIndex, mode: () => repoMode };";
  vm.runInContext(code, ctx);
  return ctx.__t;
}
const REPOS = [
  { name: "a", paused: true, in_flight: 0, queued: 3 },
  { name: "b", paused: false, in_flight: 1, queued: 0 },
  { name: "c", paused: true, in_flight: 0, queued: 0 },
  { name: "d", paused: false, in_flight: 0, queued: 2 },
];

test("scene: active mode is the default and pages only unpaused repos", () => {
  const t = sceneSandbox();
  assert.equal(t.mode(), "active");
  assert.deepEqual([...t.orderedRepos({ repos: REPOS }).map((r) => r.name)], ["b", "d"]);
  assert.deepEqual([...t.orderedRepos({ repos: REPOS }, "all").map((r) => r.name)], ["b", "d", "a", "c"]);
});

test("scene: zero active repos falls back to every repo", () => {
  const t = sceneSandbox();
  const paused = REPOS.map((r) => ({ ...r, paused: true, in_flight: 0 }));
  assert.equal(t.orderedRepos({ repos: paused }).length, 4);
  assert.equal(t.repoModePill({ repos: paused }), null, "nothing to toggle when none active");
});

test("scene: a paused repo with lanes in flight or open asks stays in active mode, and the pill counts it", () => {
  const t = sceneSandbox();
  const repos = [...REPOS, { name: "e", paused: true, in_flight: 2, queued: 0 }];
  const asks = [{ id: 1, repo: "c" }];
  const names = [...t.orderedRepos({ repos, asks }).map((r) => r.name)];
  assert.deepEqual(names, ["b", "d", "e", "c"], "unpaused first, then most in flight; a (paused, idle, no asks) hidden");
  assert.equal(t.repoModePill({ repos, asks }, "active").label, `active ${names.length}`, "pill count matches what the scene pages");
});

test("scene: [active N] / [all M] pill, hidden when every repo is active; mode persists", () => {
  const t = sceneSandbox();
  assert.deepEqual({ ...t.repoModePill({ repos: REPOS }, "active") }, { mode: "active", label: "active 2", next: "all" });
  assert.deepEqual({ ...t.repoModePill({ repos: REPOS }, "all") }, { mode: "all", label: "all 4", next: "active" });
  assert.equal(t.repoModePill({ repos: REPOS.map((r) => ({ ...r, paused: false })) }), null);
  assert.equal(sceneSandbox({ "drover.scene-repos": "all" }).mode(), "all");
  assert.ok(sceneSrc22.includes('class="hrm"'), "pill missing from scene chrome");
  assert.ok(sceneSrc22.includes("localStorage.setItem('drover.scene-repos', repoMode)"), "pill click must persist the mode");
});

function laneLog() {
  const ctx = {};
  vm.createContext(ctx);
  vm.runInContext(slice(appSrc, "function esc(", "// --- pure:begin") + "globalThis.__f = laneLogHtml;", ctx);
  return ctx.__f;
}

test("lane log: leading > prompt collapses behind ▸ prompt (N lines); later quotes stay inline", () => {
  const html = laneLog()("> line one\n>\n> line two\n\nworking on it\n> HEADS-UP: merge");
  assert.match(html, /^<div class="lane-log"><details class="lt-prompt"><summary><span class="lt-tw">▸<\/span> prompt \(2 lines\)<\/summary>/);
  assert.ok(!/<details[^>]* open/.test(html), "prompt starts collapsed");
  assert.ok(html.includes("<p>working on it</p>"), "live activity sits outside the collapsed prompt");
  assert.ok(html.includes("<blockquote>HEADS-UP: merge</blockquote>"));
  assert.ok(!laneLog()("no prompt here").includes("lt-prompt"));
});

test("lane log: headings, bullets, numbered lists, bold and inline code", () => {
  const html = laneLog()("## Plan\n- first **bold**\n- use `x()`\n1. step\nplain");
  assert.ok(html.includes('<p class="lt-h h2">Plan</p>'));
  assert.ok(html.includes("<ul><li>first <b>bold</b></li><li>use <code>x()</code></li></ul><ol><li>step</li></ol><p>plain</p>"));
});

test("lane log: fenced code keeps its language and highlights keywords, strings, numbers, comments", () => {
  const html = laneLog()("```sh\nif true; then echo \"hi\" 42 # note\nfi\n```\nafter");
  assert.ok(html.includes('<pre class="lt-code" data-lang="sh"><code>'));
  assert.ok(html.includes('<span class="tk-k">if</span>'));
  assert.ok(html.includes('<span class="tk-s">&quot;hi&quot;</span>'));
  assert.ok(html.includes('<span class="tk-n">42</span>'));
  assert.ok(html.includes('<span class="tk-c"># note</span>'));
  assert.ok(html.endsWith("<p>after</p></div>"));
  assert.ok(laneLog()("```\nhttps://x.y/z\n```").includes("https://x.y/z"), "a URL is not a comment");
  assert.ok(laneLog()("```js\nlet a\n").includes('<span class="tk-k">let</span>'), "an unclosed fence (cut tail) still renders");
});

test("lane log: [tool] rows get completed/failed/pending chips; multi-line titles fold the rest", () => {
  const html = laneLog()("[tool] cargo test (completed)\n[tool] rm x (failed)\n[tool] wait (pending)\n[tool] cat <<EOF\nbody\nEOF (completed)\n[tool] no status");
  assert.ok(html.includes('<div class="lt-tool"><span class="lt-tt">cargo test</span><i class="lt-st g">completed</i></div>'));
  assert.ok(html.includes('<span class="lt-tt">rm x</span><i class="lt-st r">failed</i>'));
  assert.ok(html.includes('<span class="lt-tt">wait</span><i class="lt-st a">pending</i>'));
  assert.ok(html.includes('<span class="lt-tt">cat &lt;&lt;EOF</span><i class="lt-st g">completed</i><details><summary>+2 lines</summary><pre>body\nEOF</pre></details>'));
  assert.ok(html.includes('<span class="lt-tt">no status</span></div>'));
});

test("lane log: a status-less [tool] row does not swallow later prose ending in a status", () => {
  const html = laneLog()("[tool] npm test\nThe build broke here (failed)\nmore text");
  assert.ok(html.includes('<div class="lt-tool"><span class="lt-tt">npm test</span></div>'), "unfinished row stays one line, no chip");
  assert.ok(html.includes("<p>The build broke here (failed)</p><p>more text</p>"), "prose after it renders as prose");
  const cont = laneLog()("[tool] echo \"a\nb\" (completed)\nafter");
  assert.ok(cont.includes('<span class="lt-tt">echo &quot;a</span><i class="lt-st g">completed</i>'), "open quote still joins lines");
  assert.ok(cont.endsWith("<p>after</p></div>"));
});

test("lane log: every untrusted string is escaped (no XSS through markdown, code, tools or fence lang)", () => {
  const evil = '<img src=x onerror=alert(1)>';
  const html = laneLog()(`> ${evil}\n## ${evil}\n- **${evil}**\n\`${evil}\`\n\`\`\`"><script>\n${evil}\n\`\`\`\n[tool] ${evil} (failed)\n${evil}`);
  assert.ok(!/<img|<script|onerror=alert\(1\)>/.test(html.replace(/&lt;img src=x onerror=alert\(1\)&gt;/g, "")), html);
  assert.ok(!html.includes('data-lang="\\"'), "fence lang cannot break out of the attribute");
  assert.equal(laneLog()(""), '<div class="lane-log"><p class="m">(empty log)</p></div>');
});

test("lane sheet renders the tail through laneLogHtml, styled in board.css", () => {
  assert.ok(appSrc.includes("laneSheetHeaderHtml(lane, q)"));
  assert.ok(appSrc.includes("logHost.innerHTML = laneLogHtml(res.tail);"));
  const css = fs.readFileSync(path.join(process.cwd(), "dist/board.css"), "utf8");
  for (const sel of [".lt-prompt", ".lt-tool", ".lt-st.g", ".lt-st.r", ".lt-st.a", ".lt-code", ".tk-k", ".hs .hrm"]) {
    assert.ok(css.includes(sel), `board.css missing ${sel}`);
  }
});

// ---- #20: one blocked-by pill + dependency DAG rail ----
test("blockedInfo merges blocked_by with a 'blocked by' waiting note into one deduped list", () => {
  assert.deepEqual({ ...pure.blockedInfo("blocked by #3", [3, 5], 9) }, { blocked: [3, 5], waiting: "" });
  assert.deepEqual({ ...pure.blockedInfo("blocked by #7, #2", [], 9) }, { blocked: [2, 7], waiting: "" });
  assert.deepEqual({ ...pure.blockedInfo("Blocked by #4 until 2026-12-20", null, 9) }, { blocked: [4], waiting: "" }, "only #N counts from the note");
  assert.deepEqual({ ...pure.blockedInfo("heavy slot", [3], 9) }, { blocked: [3], waiting: "heavy slot" }, "other notes stay");
  assert.deepEqual({ ...pure.blockedInfo(undefined, undefined, 9) }, { blocked: [], waiting: "" });
  assert.deepEqual({ ...pure.blockedInfo("blocked by #9", [9], 9) }, { blocked: [], waiting: "" }, "never itself");
  assert.equal(pure.blockedText([3, 5]), "blocked by #3, #5");
  assert.equal(pure.blockedText([]), "");
});

const R = (number, blocked = [], repo = "a") => ({ repo, number, blocked });

test("dagLayout: one track per blocker spanning its dependents; overlapping spans get separate tracks", () => {
  // 0:#1  1:#2(<-1)  2:#3(<-1)  3:#4(<-2)
  const lay = pure.dagLayout([R(1), R(2, [1]), R(3, [1]), R(4, [2])]);
  assert.equal(lay.tracks, 2);
  assert.deepEqual(lay.edges.map((e) => ({ ...e })), [
    { from: 0, to: 1, track: 0 },
    { from: 0, to: 2, track: 0 },
    { from: 1, to: 3, track: 1 },
  ]);
  assert.deepEqual([...lay.nodes], [0, 1, 2, 3]);
  // disjoint spans reuse track 0
  const seq = pure.dagLayout([R(1), R(2, [1]), R(3), R(4, [3])]);
  assert.equal(seq.tracks, 1);
  assert.deepEqual(seq.edges.map((e) => e.track), [0, 0]);
});

test("dagLayout (#34): a chain reuses one column; a 15-issue chain stays at one track", () => {
  // #1 -> #2 -> #3: the span ending on #2 frees its column for the span starting at #2
  const chain = pure.dagLayout([R(1), R(2, [1]), R(3, [2])]);
  assert.equal(chain.tracks, 1);
  assert.deepEqual(chain.edges.map((e) => e.track), [0, 0]);
  const long = pure.dagLayout(Array.from({ length: 15 }, (_, i) => R(i + 1, i ? [i] : [])));
  assert.equal(long.tracks, 1);
  assert.equal(long.edges.length, 14);
});

test("dag geometry (#34): narrow hosts tighten the pitch and cap the rail at <= 64px", () => {
  assert.equal(pure.dagGeom(390), pure.DAG_TIGHT);
  assert.equal(pure.dagGeom(559), pure.DAG_TIGHT);
  assert.equal(pure.dagGeom(560), pure.DAG);
  assert.equal(pure.dagGeom(0), pure.DAG, "unmeasured host keeps the default");
  for (const t of [1, 5, 11, 40]) assert.ok(pure.dagWidth(t, pure.DAG_TIGHT) <= 64, `${t} tracks fit 64px`);
  assert.equal(pure.dagWidth(40, pure.DAG_TIGHT), pure.dagWidth(pure.DAG_TIGHT.max, pure.DAG_TIGHT), "overflow columns fold");
  // a wide 15-issue multi-blocker DAG (every issue blocked by all earlier ones) at 390px
  const rows = Array.from({ length: 15 }, (_, i) => R(i + 1, Array.from({ length: i }, (_, j) => j + 1)));
  const lay = pure.dagLayout(rows);
  assert.ok(lay.tracks > pure.DAG_TIGHT.max);
  const g = pure.dagGeom(390);
  const svg = pure.dagSvg(lay, rows.map((_, i) => 20 + i * 40), 620, g);
  const w = Number(svg.match(/width="(\d+)"/)[1]);
  assert.ok(w <= 64, `rail ${w}px`);
  const xs = [...svg.matchAll(/d="M[\d.]+ [\d.]+H[\d.]+Q([\d.]+)/g)].map((m) => Number(m[1]));
  assert.ok(Math.max(...xs) <= w, "no edge drawn past the rail");
  assert.match(svg, /class="t\d ov"/, "folded edges are dashed");
});

test("dagSvg (#34): each column gets a muted chain colour", () => {
  const lay = pure.dagLayout([R(1), R(2, [1]), R(3, [1]), R(4, [2]), R(5, [3]), R(6, [4]), R(7, [5])]);
  const svg = pure.dagSvg(lay, [10, 30, 50, 70, 90, 110, 130], 140);
  const cls = new Set([...svg.matchAll(/<path [^>]*class="(t\d)/g)].map((m) => m[1]));
  assert.ok(cls.size >= 2, "parallel chains are distinct");
  for (const e of lay.edges) assert.match(svg, new RegExp(`class="t${e.track % 4}" data-dag-from="${e.from}" data-dag-to="${e.to}"`));
});

test("blockedHtml (#34): one non-breaking chip per blocker inside a wrapping flex group", () => {
  assert.equal(
    pure.blockedHtml([214, 216, 238]),
    '<span class="blk" data-blocked title="blocked by #214, #216, #238"><span class="blk-k">blocked by</span><span class="lbl paused">#214</span><span class="lbl paused">#216</span><span class="lbl paused">#238</span></span>',
  );
  assert.equal(pure.blockedHtml([]), "");
  assert.equal(pure.blockedHtml(["<x>"]), "", "non-numbers never reach the markup");
  const html = fs.readFileSync(path.join(process.cwd(), "dist/index.html"), "utf8");
  assert.match(html, /\.blk\{display:inline-flex;flex-wrap:wrap;[^}]*gap:/);
  assert.match(html, /\.lbl\{[^}]*white-space:nowrap/);
  assert.ok(!html.includes(".lbl[data-blocked]{white-space:normal}"), "no wrapping inside one bordered pill");
});

test("rail (#34) sits on the right of the rows", () => {
  const html = fs.readFileSync(path.join(process.cwd(), "dist/index.html"), "utf8");
  assert.match(html, /\.dag-host\.dag-on\{padding-right:var\(--dag-w,0\)\}/);
  assert.match(html, /\.dag\{position:absolute;right:0;/);
  for (const t of ["t0", "t1", "t2", "t3"]) assert.ok(html.includes(`.dag path.${t}{stroke:`), `colour ${t}`);
});

test("dagLayout: blockers below dependents, other repos, hidden rows and self-links draw no wrong edges", () => {
  const up = pure.dagLayout([R(5, [6]), R(6)]);
  assert.deepEqual(up.edges.map((e) => ({ ...e })), [{ from: 1, to: 0, track: 0 }]);
  const none = pure.dagLayout([R(1), R(2, [1], "b"), R(3, [99]), R(4, [4])]);
  assert.deepEqual([...none.edges], []);
  assert.equal(none.tracks, 0);
  assert.deepEqual(pure.dagLayout([]).edges.length, 0);
});

test("dagNeighbors gives direct blockers and dependents only", () => {
  const lay = pure.dagLayout([R(1), R(2, [1]), R(3, [2])]);
  assert.deepEqual({ ...pure.dagNeighbors(lay, 1) }, { up: [0], down: [2] });
  assert.deepEqual({ ...pure.dagNeighbors(lay, 0) }, { up: [], down: [1] });
  assert.deepEqual({ ...pure.dagNeighbors(null, 0) }, { up: [], down: [] });
});

test("dagShown: auto-on for a filtered repo with edges; the toggle forces on or off", () => {
  const lay = pure.dagLayout([R(1), R(2, [1])]);
  assert.equal(pure.dagShown("", "a", lay), true);
  assert.equal(pure.dagShown("", "", lay), false);
  assert.equal(pure.dagShown("1", "", lay), true);
  assert.equal(pure.dagShown("0", "a", lay), false);
  assert.equal(pure.dagShown("1", "a", pure.dagLayout([R(1)])), false, "no edges, no rail");
});

test("dagPath draws node → elbow → track → elbow → node, in either direction", () => {
  assert.equal(pure.dagPath({ track: 0 }, 10, 50), "M6.5 10H11.5Q16.5 10 16.5 15V45Q16.5 50 11.5 50H6.5");
  assert.equal(pure.dagPath({ track: 1 }, 50, 10), "M6.5 50H21.5Q26.5 50 26.5 45V15Q26.5 10 21.5 10H6.5");
  assert.equal(pure.dagPath({ track: 0 }, 10, 14), "M6.5 10H14.5Q16.5 10 16.5 12V12Q16.5 14 14.5 14H6.5", "tight rows shrink the elbow");
  assert.equal(pure.dagWidth(0), 0);
  assert.equal(pure.dagWidth(2), 33);
});

test("dagSvg renders one path per edge and hollow nodes for blocked rows", () => {
  const lay = pure.dagLayout([R(1), R(2, [1]), R(3, [1])]);
  const svg = pure.dagSvg(lay, [20, 60, 100], 120);
  assert.match(svg, /^<svg class="dag" width="23" height="120" viewBox="0 0 23 120" aria-hidden="true">/);
  assert.equal((svg.match(/<path /g) || []).length, 2);
  assert.match(svg, /data-dag-from="0" data-dag-to="2"/);
  assert.match(svg, /<circle cx="6.5" cy="20" r="3" data-dag-node="0"><\/circle>/);
  assert.match(svg, /data-dag-node="1" class="bk"/);
  assert.equal(pure.dagSvg(pure.dagLayout([R(1)]), [1], 10), "");
  assert.equal((pure.dagSvg(lay, [20, 60], 120).match(/<path /g) || []).length, 1, "unmeasured rows are skipped");
});

const DAG_Q = [
  { repo: "a", issue: 1, stage: "impl" },
  { repo: "a", issue: 2, stage: "queued", position: 1, waiting: "blocked by #1", blocked_by: [1] },
  { repo: "a", issue: 3, stage: "queued", position: 2, waiting: "blocked by #1, #2", blocked_by: [2, 1] },
];

test("[queue] a blocked row shows one 'blocked by #N, #M' pill, not a waiting note beside it", () => {
  const { t, host } = boardSandbox({ queue: DAG_Q });
  t.renderQueue();
  const row = (n) => host.innerHTML.split(`data-issue-num="${n}"`)[1].split("data-issue-num=")[0];
  assert.equal((row(3).match(/data-blocked/g) || []).length, 1);
  assert.match(row(3), /<span class="blk" data-blocked title="blocked by #1, #2"><span class="blk-k">blocked by<\/span><span class="lbl paused">#1<\/span><span class="lbl paused">#2<\/span><\/span>/);
  assert.equal((row(2).match(/data-blocked/g) || []).length, 1);
  assert.ok(!/<span class="lbl paused">blocked by/.test(row(3)), "no separate waiting note");
  assert.ok(!row(1).includes("blocked by"));
});

test("[queue] graph chip and rail: auto-on with a repo filter, off unfiltered, toggle overrides", () => {
  const on = boardSandbox({ queue: DAG_Q, repoFilter: "a", dagMode: "" });
  on.t.renderQueue();
  assert.match(on.host.innerHTML, /<button type="button" class="on" data-dag-toggle><span>graph<\/span><\/button>/);
  assert.match(on.host.innerHTML, /<div class="dag-host dag-on" data-dag-host>/);
  assert.match(on.host.innerHTML, /data-issue-num="1"[^>]*data-dag-i="0"/);
  assert.equal(on.ctx.state.dag.edges.length, 3);

  const off = boardSandbox({ queue: DAG_Q, dagMode: "" });
  off.t.renderQueue();
  assert.match(off.host.innerHTML, /<button type="button" class="" data-dag-toggle>/);
  assert.match(off.host.innerHTML, /<div class="dag-host" data-dag-host>/);
  assert.equal(off.ctx.state.dag, null);

  const forced = boardSandbox({ queue: DAG_Q, dagMode: "1" });
  forced.t.renderQueue();
  assert.match(forced.host.innerHTML, /dag-host dag-on/);

  const plain = boardSandbox({ queue: Q, repoFilter: "a" });
  plain.t.renderQueue();
  assert.ok(!plain.host.innerHTML.includes("data-dag-toggle"), "no blockers, no chip");
});

const steps = (q, o) => pure.workflowSteps(q, o).map((s) => `${s.label}:${s.status}`).join(" ");

test("workflow stepper: core stages always, arch/design/verify only when configured or used", () => {
  assert.equal(steps({ stage: "impl" }), "impl:active checks:todo review:todo merged:todo");
  assert.equal(steps({ stage: "queued" }), "impl:todo checks:todo review:todo merged:todo");
  assert.equal(
    steps({ stage: "review", pr_number: 3, workflow: { done: [] } }, { roles: ["impl", "rev", "architect", "design", "verify"] }),
    "arch:skip design:skip impl:done checks:done review:active verify:todo merged:todo",
    "configured pre-impl stages this issue skipped show as skipped, not done",
  );
  assert.equal(
    steps({ stage: "review", pr_number: 3 }, { roles: ["architect", "design"] }),
    "arch:done design:done impl:done checks:done review:active merged:todo",
    "workflow.done not reported: passed stages are not claimed skipped",
  );
  assert.equal(
    steps({ stage: "impl", workflow: { done: ["design"], notes: { design: "use tabs" } } }),
    "design:done impl:active checks:todo review:todo merged:todo",
    "present in workflow, not configured: still shown",
  );
  assert.equal(steps({ stage: "architect" }), "arch:active impl:todo checks:todo review:todo merged:todo");
  assert.equal(steps({ stage: "verify", workflow: { verify: null } }, { roles: [] }), "impl:done checks:done review:done verify:active merged:todo");
  assert.equal(steps({ stage: "ready-to-merge" }), "impl:done checks:done review:done merged:active");
  assert.equal(steps({ stage: "merged" }), "impl:done checks:done review:done merged:done");
  assert.equal(steps({ stage: "parked", workflow: { done: ["architect"] } }), "arch:done impl:todo checks:todo review:todo merged:todo");
});

test("workflow stepper: a fix round marks the stage that sent it back red", () => {
  assert.equal(steps({ stage: "fix", last_verdict: "FAIL: x" }, { checks: "fail" }), "impl:active checks:fail review:todo merged:todo");
  assert.equal(steps({ stage: "fix", last_verdict: "FAIL: x" }, { checks: "pass" }), "impl:active checks:todo review:fail merged:todo");
  assert.equal(
    steps({ stage: "fix", workflow: { verify: { sha: "a", pass: false } } }, { checks: "pass" }),
    "impl:active checks:todo review:todo verify:fail merged:todo",
  );
  assert.equal(steps({ stage: "fix" }), "impl:active checks:todo review:todo merged:todo");
});

test("workflow stepper: waiting-ask sits on the pending pre-impl stage, else impl / review", () => {
  const roles = ["design", "architect"];
  assert.equal(steps({ stage: "waiting-ask" }, { roles }), "arch:active design:todo impl:todo checks:todo review:todo merged:todo");
  assert.equal(steps({ stage: "waiting-ask", workflow: { done: ["architect"] } }, { roles }), "arch:done design:active impl:todo checks:todo review:todo merged:todo");
  assert.equal(steps({ stage: "waiting-ask", pr_number: 4 }), "impl:done checks:done review:active merged:todo");
  assert.equal(steps({ stage: "waiting-ask" }), "impl:active checks:todo review:todo merged:todo");
});

test("stepper html: arch/design notes are buttons revealing an escaped summary; others plain", () => {
  const { g } = sheetSandbox();
  const html = g.stepperHtml(pure.workflowSteps({ stage: "impl", workflow: { done: ["design", "architect"], notes: { design: "<b>tabs</b>", architect: " " } } }));
  assert.match(html, /<div class="wf" data-stepper><span class="wf-s wf-done" data-step="architect" data-step-status="done">✓ arch<\/span>/, "blank note: no button");
  assert.match(html, /<button type="button" class="wf-s wf-done" data-step="design" data-step-status="done" aria-expanded="false"><span>✓ design<\/span><\/button>/);
  assert.match(html, /<span class="wf-s wf-active" data-step="impl" data-step-status="active">impl<\/span>/);
  assert.match(html, /<div class="wf-note body-md" data-step-note="design" hidden>&lt;b&gt;tabs&lt;\/b&gt;<\/div>/);
  assert.equal(g.stepperHtml([]), "");
  const btnCss = (fs.readFileSync(path.join(process.cwd(), "dist/index.html"), "utf8").match(/button\.wf-s\{([^}]*)\}/) || [])[1];
  assert.ok(btnCss != null && !/border|padding/.test(btnCss), "button.wf-s must keep the .wf-s / .wf-done / .wf-fail border");
  for (const s of ["${stepperHtml(steps, loop)}", "loopInfo(q, state.status)", "bindStepper(root);", "workflowSteps(q, { roles: repoCfg?.roles || [], checks: ckNow })"]) {
    assert.ok(appSrc.includes(s), `issue sheet missing ${s}`);
  }
});

test("gatePills: failed first, then timed, cached, skipped; summary-only failures still get a pill", () => {
  assert.deepEqual(pure.gatePills(pure.parseGates(GK_FAIL)).map((p) => `${p.kind}:${p.id}`), [
    "fail:core/hygiene", "fail:local/ui-checks", "ok:core/docs", "cached:core/rules", "skip:core/duplication",
  ]);
  assert.deepEqual(pure.gatePills(pure.parseGates("1 failed: core/x · setup 0.1s")).map((p) => `${p.kind}:${p.id}`), ["fail:core/x"]);
  assert.deepEqual(pure.gatePills(pure.parseGates("")), []);
  const retried = pure.parseGates("FAIL  rust/test  3.0s / 60s\nok    rust/test  2.0s / 60s\nok    core/docs  0.1s / 5s");
  assert.deepEqual(pure.gatePills(retried).map((p) => `${p.kind}:${p.id}`), ["ok:rust/test", "ok:core/docs"], "retried gate: one pill, last result");
});

test("checksChip: `N/N ✓` on pass, `✗ <gate>` (+more) on fail, plain chip without gate output", () => {
  assert.deepEqual({ ...pure.checksChip({ kind: "checks-pass", data: { tail: GK_PASS } }), title: "" }, { pass: true, text: "3/3 ✓", title: "" });
  const f = pure.checksChip({ kind: "checks-fail", data: { tail: GK_FAIL } });
  assert.deepEqual([f.pass, f.text, f.title], [false, "✗ core/hygiene +1", "core/hygiene, local/ui-checks"]);
  assert.equal(pure.checksChip({ kind: "checks-fail", data: { tail: "FAIL  rust/clippy  3.0s / 60s" } }).text, "✗ rust/clippy");
  assert.equal(pure.checksChip({ kind: "checks-fail", data: {} }).text, "checks ✗");
  assert.equal(pure.checksChip(null), null);
});

test("queue rows show the per-gate checks chip for the current head", () => {
  const { t, host } = sheetSandbox({
    status: { repos: [{ name: "a" }], open_asks: [] },
    queue: [{ repo: "a", issue: 4, stage: "fix", pr_number: 9, head_sha: "h1" }, { repo: "a", issue: 5, stage: "review", pr_number: 10 }],
    events: [
      { seq: 1, kind: "checks-fail", repo: "a", issue: 4, data: { head_sha: "h1", tail: "FAIL  rust/clippy  3.0s / 60s\n1 failed: rust/clippy" } },
      { seq: 2, kind: "checks-pass", repo: "a", issue: 5, data: { tail: GK_PASS } },
    ],
  });
  t.renderQueue();
  const row = (n) => host.innerHTML.split(`data-issue-num="${n}"`)[1].split("data-issue-num=")[0];
  assert.match(row(4), /<span class="lbl bad" data-checks="fail" title="rust\/clippy">✗ rust\/clippy<\/span>/);
  assert.match(row(5), /<span class="lbl ok" data-checks="pass" title="4 gates passed · setup 0\.5s">3\/3 ✓<\/span>/);
  assert.ok(!host.innerHTML.includes("data-stepper"), "rows keep the single stage badge");
});

test("ciStatus reads the entry's ci field or ci / nightly events; chip links only http(s) runs", () => {
  assert.equal(pure.ciStatus({ repo: "a", issue: 1 }, []), null);
  const own = pure.ciStatus({ repo: "a", issue: 1, ci: { name: "build", conclusion: "failure", url: "https://gh/run/1" } }, []);
  assert.deepEqual([own.tone, own.name, own.url], ["fail", "build", "https://gh/run/1"]);
  assert.equal(pure.ciStatus({ repo: "a", issue: 1, ci_status: "in_progress" }, []).tone, "pending");
  const evs = [
    { seq: 1, kind: "ci", repo: "a", issue: 1, data: { status: "success", name: "ci" } },
    { seq: 2, kind: "job-nightly", repo: "a", issue: null, data: { ok: false, tail: "x" } },
    { seq: 3, kind: "ci", repo: "b", issue: 1, data: { status: "failure" } },
    { seq: 4, kind: "checks-fail", repo: "a", issue: 1 },
  ];
  assert.equal(pure.ciStatus({ repo: "a", issue: 1 }, evs).tone, "pass", "row: own issue only");
  const wide = pure.ciStatus({ repo: "a", issue: 1 }, evs, "a", 1, true);
  assert.deepEqual([wide.tone, wide.name], ["pass", "ci"], "sheet: the issue's own CI wins over a newer nightly");
  assert.equal(pure.ciStatus({ repo: "a", issue: 2 }, [{ seq: 1, kind: "job-nightly", repo: "a", data: { error: "boom" } }], "a", 2, true).tone, "fail");

  const prFail = [
    { seq: 1, kind: "ci", repo: "a", issue: 1, data: { conclusion: "failure" } },
    { seq: 2, kind: "job-nightly", repo: "a", issue: null, data: { ok: true } },
  ];
  assert.equal(pure.ciStatus({ repo: "a", issue: 1 }, prFail, "a", 1, true).tone, "fail", "a newer nightly pass never hides a failed PR run");
  const repoCi = [
    { seq: 1, kind: "ci", repo: "a", issue: null, data: { conclusion: "failure" } },
    { seq: 2, kind: "github-actions", repo: "a", data: { conclusion: "failure" } },
  ];
  assert.equal(pure.ciStatus({ repo: "a", issue: 1 }, repoCi, "a", 1, true), null, "repo-wide: only job-nightly counts");
  const fallback = pure.ciStatus({ repo: "a", issue: 1 }, [...repoCi, { seq: 0, kind: "job-nightly", repo: "a", data: { ok: true } }], "a", 1, true);
  assert.deepEqual([fallback.tone, fallback.name], ["pass", "nightly"]);

  const tone = (v) => pure.ciStatus({ repo: "a", issue: 1, ci: v }, [])?.tone;
  for (const v of ["startup_failure", "stale", "failure", "cancelled", "timed_out"]) assert.equal(tone(v), "fail", v);
  for (const v of ["queued", "in_progress", "pending", "waiting"]) assert.equal(tone(v), "pending", v);
  for (const v of ["neutral", "skipped", "completed", "weird"]) assert.equal(tone(v), "neutral", v);
  assert.equal(tone({ status: "completed", conclusion: null }), "neutral", "completed without conclusion is not pending");

  const { g } = sheetSandbox();
  assert.equal(g.ciChipHtml({ tone: "pass", name: "ci", state: "success", url: "https://gh/r/1" }),
    '<a class="lbl ok" data-ci="pass" title="ci: success" href="https://gh/r/1" target="_blank" rel="noopener">ci ✓</a>');
  assert.equal(g.ciChipHtml({ tone: "fail", name: "<n>", state: "x", url: "javascript:alert(1)" }),
    '<span class="lbl bad" data-ci="fail" title="&lt;n&gt;: x">&lt;n&gt; ✗</span>');
  assert.equal(g.ciChipHtml(null), "");
  assert.equal(g.ciChipHtml({ tone: "neutral", name: "ci", state: "skipped", url: "" }), '<span class="lbl skip" data-ci="neutral" title="ci: skipped">ci –</span>');
  assert.equal(g.prInlineHtml({ repo: "a", issue: 1, ci: "failure" }), '<span class="lbl bad" data-ci="fail" title="ci: failure">ci ✗</span>', "no PR: CI chip still shows");
  assert.equal(g.prInlineHtml({ repo: "a", issue: 1, ci: "failure" }, { ci: false }), "");
  assert.match(g.prInlineHtml({ repo: "a", issue: 1, pr_number: 2, ci: "success" }), /data-ci="pass"/);
  assert.ok(!g.prInlineHtml({ repo: "a", issue: 1, pr_number: 2, ci: "success" }, { ci: false }).includes("data-ci"));
});

const evn = (seq, kind = "merged", ts = seq) => ({ seq, ts, kind, repo: "r" });

test("logbook: page URLs carry repo, server-side kind list, before_seq and limit", () => {
  assert.equal(pure.eventsUrl(), `/api/v1/events?limit=${pure.EVENT_PAGE}`);
  assert.equal(
    pure.eventsUrl({ repo: "drover ui", kinds: pure.EVENT_KINDS.asks, before: 42 }),
    "/api/v1/events?repo=drover%20ui&kind=ask-opened,ask-answered,needs-decision&before_seq=42&limit=100",
  );
  assert.equal(pure.eventsUrl({ kinds: pure.EVENT_KINDS.merges, limit: 350 }), "/api/v1/events?kind=merged&limit=350");
  assert.deepEqual(pure.EVENT_KINDS.verdicts, ["verdict"]);
  assert.equal(pure.EVENT_KINDS.all, undefined, "[all] stays unfiltered");
  assert.equal(pure.EVENT_KINDS.lanes, undefined, "[lanes] kinds are open-ended: client-side only");
  for (const k of [...pure.EVENT_KINDS.merges, ...pure.EVENT_KINDS.verdicts, ...pure.EVENT_KINDS.asks]) {
    assert.ok(pure.EVENT_KINDS.important.includes(k), `[important] covers ${k}`);
  }
});

test("logbook: a page shows whether drover honoured before_seq and kind", () => {
  const page = [evn(9), evn(8, "verdict")];
  assert.deepEqual(pure.pageHonours(page, { before: 10, kinds: ["merged", "verdict"] }), { before: true, kind: true });
  assert.deepEqual(pure.pageHonours(page, { before: 9 }), { before: false, kind: true }, "seq 9 at before_seq=9: ignored");
  assert.deepEqual(pure.pageHonours(page, { kinds: ["merged"] }), { before: true, kind: false }, "a verdict in a merged page");
  assert.deepEqual(pure.pageHonours([], { before: 1, kinds: ["merged"] }), { before: true, kind: true });
});

test("logbook: older pages merge below loaded events, deduped and newest first", () => {
  assert.equal(pure.oldestSeq([]), null);
  assert.equal(pure.oldestSeq([evn(7), evn(3), evn(5)]), 3);
  const merged = pure.mergeEvents([evn(10), evn(9)], [evn(9), evn(4), evn(2)]);
  assert.deepEqual(merged.map((e) => e.seq), [10, 9, 4, 2]);
});

test("logbook: live refreshes prepend new events and keep scrolled-back history", () => {
  const log = [evn(100), evn(99), evn(20), evn(10)];
  const fresh = [evn(102), evn(101), evn(100)];
  assert.deepEqual(pure.foldLive(log, fresh).map((e) => e.seq), [102, 101, 100, 99, 20, 10]);
  assert.deepEqual(pure.foldLive([], fresh).map((e) => e.seq), [102, 101, 100], "nothing loaded yet: the live window");
  // A full window that starts above everything loaded leaves an unknown gap: restart from the live window.
  const full = Array.from({ length: pure.BOARD_EVENTS }, (_, i) => evn(1000 - i));
  assert.deepEqual(pure.foldLive(log, full).map((e) => e.seq), full.map((e) => e.seq));
  assert.equal(pure.foldLive(log, full.slice(0, 5)).length, log.length + 5, "a short window is complete: no gap");
});

test("logbook: renders from the paged log with an auto-loading [load older events] pager", () => {
  const body = appSrc.slice(appSrc.indexOf("function renderEvents("), appSrc.indexOf("const LIVE_LANE_STATES"));
  assert.ok(body.includes("log.events.filter("), "rows come from the paged logbook, not the live window");
  assert.ok(body.includes('id="ev-more"') && body.includes("load older events"), "pager button missing");
  assert.ok(body.includes("watchOlder("), "scroll-to-bottom auto-load missing");
  assert.ok(appSrc.includes("new IntersectionObserver("), "auto-load needs an IntersectionObserver");
  assert.ok(appSrc.includes("foldLive(state.log.events, state.events)"), "SSE refresh must fold into the logbook");
});

// Runs the real logbook()/loadOlderEvents() against a fake drover. `honours` picks which params it applies.
function logbookHarness(all, honours) {
  const src = (from, to) => appSrc.slice(appSrc.indexOf(from), appSrc.indexOf(to));
  const calls = [];
  const ctx = {
    ...pure,
    state: { tab: "events", eventFilter: "merges", repoFilter: "", events: all.slice(0, 5), log: { key: "" }, eventCaps: { kind: null, before: null } },
    $: () => null,
    renderEvents: () => {},
    showToast: (m) => { throw new Error(`unexpected toast: ${m}`); },
    api: async (url) => {
      calls.push(url);
      const u = new URL(url, "http://x");
      let evs = all;
      const kinds = u.searchParams.get("kind");
      const before = u.searchParams.get("before_seq");
      if (honours.kind && kinds) evs = evs.filter((e) => kinds.split(",").includes(e.kind));
      if (honours.before && before) evs = evs.filter((e) => e.seq < Number(before));
      return evs.slice(0, Math.min(500, Number(u.searchParams.get("limit"))));
    },
  };
  vm.createContext(ctx);
  vm.runInContext(src("function logbook(", "let olderObs") + "\nthis.logbook = logbook; this.loadOlderEvents = loadOlderEvents;", ctx);
  return { ctx, calls };
}
// 400 events, newest first; every 10th is a merge.
const history = Array.from({ length: 400 }, (_, i) => evn(400 - i, (400 - i) % 10 ? "lane-ended" : "merged"));
const mergeSeqs = (evs) => evs.filter((e) => e.kind === "merged").map((e) => e.seq);

test("logbook: drover honouring kind + before_seq pages merges with server-side filtering", async () => {
  const { ctx, calls } = logbookHarness(history, { kind: true, before: true });
  await ctx.loadOlderEvents();
  assert.equal(calls[0], "/api/v1/events?kind=merged&before_seq=396&limit=100");
  assert.deepEqual(ctx.state.eventCaps, { kind: true, before: true });
  assert.ok(ctx.state.log.done, "fewer than a page of merges left: start of log");
  assert.deepEqual(mergeSeqs(ctx.logbook().events), mergeSeqs(history), "every merge loaded once, newest first");
  await ctx.loadOlderEvents();
  assert.equal(calls.length, 1, "done: no more requests");
});

test("logbook: drover ignoring kind + before_seq falls back to client filtering and a growing window", async () => {
  const { ctx, calls } = logbookHarness(history, { kind: false, before: false });
  await ctx.loadOlderEvents();
  assert.deepEqual(ctx.state.eventCaps, { kind: false, before: false });
  assert.equal(calls[1], "/api/v1/events?limit=350", "retried as a wider window without kind=");
  await ctx.loadOlderEvents();
  assert.equal(calls[2], "/api/v1/events?limit=450");
  assert.ok(ctx.state.log.done, "server returned less than asked: start of log");
  assert.deepEqual(mergeSeqs(ctx.logbook().events), mergeSeqs(history));
});

test("logbook: switching tab or repo restarts the log from the live window", async () => {
  const { ctx } = logbookHarness(history, { kind: true, before: true });
  await ctx.loadOlderEvents();
  assert.ok(ctx.logbook().events.length > 5);
  ctx.state.eventFilter = "verdicts";
  assert.equal(ctx.logbook().events.length, 5);
  assert.equal(ctx.logbook().done, false);
});

// ---- PR #24 round 3: review fixes ----
test("push on (first visit): waits for the new worker to activate before subscribing", async () => {
  const { deps, log } = pushRig({ firstVisit: true });
  assert.deepEqual(await push.enablePush(deps), { on: true, enabled: true });
  const at = (k) => log.findIndex((l) => l[0] === k);
  assert.ok(at("activated") >= 0 && at("activated") < at("subscribe"), "subscribed before the worker was active");
});

test("push: a worker that goes redundant rejects instead of hanging", async () => {
  const ls = [];
  const sw = { state: "installing", addEventListener: (t, f) => ls.push(f), removeEventListener() {} };
  const p = push.activated({ active: null, installing: sw });
  sw.state = "redundant"; ls.forEach((f) => f());
  await assert.rejects(p, /failed to install/);
});

test("push status: a failed key lookup still reads the browser subscription, so the row can switch off", async () => {
  const { deps, log } = pushRig({ subscribed: true, keyFails: true });
  assert.deepEqual(await push.pushStatus(deps), { on: true, enabled: false });
  assert.deepEqual(await push.disablePush(deps), { on: false });
  assert.deepEqual(log.at(-1), ["unsubscribe", "https://push.example/dev1"]);
});

test("backup tone matches whole words: unhealthy / broken / not ok are bad, never green", () => {
  const tone = (state) => pure.hostHealth({ backup: { state } }).backup.tone;
  for (const v of ["unhealthy", "broken", "not ok", "failed", "offline", "degraded", "error: r2"]) assert.equal(tone(v), "bad", v);
  for (const v of ["ok", "healthy", "streaming", "fresh", "up to date", "OK"]) assert.equal(tone(v), "ok", v);
  for (const v of ["token", "booked", "syncing"]) assert.equal(tone(v), "", v);
});

test("scene: ?scene=1 (manifest Scene shortcut) opens the scene; ?scene=0 closes it; else the stored choice", () => {
  assert.equal(pure.sceneOpenAt("?scene=1", "0"), true);
  assert.equal(pure.sceneOpenAt("?scene=0", "1"), false);
  assert.equal(pure.sceneOpenAt("", "1"), true);
  assert.equal(pure.sceneOpenAt("?x=1", null), false);
  const m = JSON.parse(fs.readFileSync(path.join(process.cwd(), "dist/manifest.webmanifest"), "utf8"));
  assert.ok(m.shortcuts.some((sc) => new URL(sc.url, "https://x/").searchParams.get("scene") === "1"));
  assert.ok(appSrc.includes("sceneOpen: sceneOpenAt(location.search,"), "state does not read ?scene=");
});

// Scene interaction handlers, run against stub elements so arrows / taps / swipes can be driven.
function sceneInput({ modal = false } = {}) {
  const on = {};
  const el = (name) => ({ addEventListener: (t, f) => { on[`${name}:${t}`] = f; }, classList: { add() {}, remove() {}, contains: () => false }, scrollTop: 0 });
  const calls = [];
  class Element { closest() { return null; } }
  const ctx = {
    S: el("S"), P: el("P"), HQ: {}, H: { classList: { contains: () => false } },
    document: { addEventListener: (t, f) => { on[`doc:${t}`] = f; }, querySelector: (q) => (modal && q === '[aria-modal="true"]' ? {} : null) },
    getSelection: () => null, localStorage: { setItem() {} },
    Element, Math, Number, Infinity,
    latestCtx: { repos: [] },
    orderedRepos: () => [{ name: "a" }, { name: "b" }], activeIndex: () => 0,
    go: (k) => calls.push(["go", k]), drawScene() {},
  };
  vm.createContext(ctx);
  vm.runInContext("var on = true, repoMode = 'active', builtKey = '';" + slice(sceneSrc22, "let swipe = null;", "document.addEventListener('visibilitychange'"), ctx);
  const tap = (timeStamp) => {
    const target = new Element();
    target.closest = (sel) => (sel === "[data-scene-lane]" ? { dataset: { sceneLane: "L" } } : null);
    let stopped = false;
    ctx.latestCtx.onLane = (n) => calls.push(["lane", n]);
    on["S:click"]({ target, timeStamp, stopPropagation: () => { stopped = true; } });
    return stopped;
  };
  return { on, calls, tap, Element };
}

test("scene: arrow keys page repos, but not while the mockup lightbox (aria-modal) is open", () => {
  for (const modal of [false, true]) {
    const t = sceneInput({ modal });
    let prevented = false;
    t.on["doc:keydown"]({ key: "ArrowRight", target: null, preventDefault: () => { prevented = true; } });
    assert.deepEqual(t.calls, modal ? [] : [["go", 1]], `modal=${modal}`);
    assert.equal(prevented, !modal);
  }
  assert.ok(appSrc.includes("el.setAttribute('aria-modal', 'true');"), "lightbox must stay marked aria-modal for the scene to see it");
});

test("scene: a swipe swallows only its own click; a later tap still opens the lane", () => {
  const t = sceneInput();
  t.on["P:pointerdown"]({ button: 0, clientX: 200, pointerId: 1 });
  t.on["P:pointerup"]({ clientX: 100, pointerId: 1, timeStamp: 1000 });
  assert.deepEqual(t.calls, [["go", 1]]);
  // No click followed the swipe (pointer released off the scene). A tap much later must not be eaten.
  assert.equal(t.tap(5000), false);
  assert.deepEqual(t.calls.at(-1), ["lane", "L"]);
  // The click the swipe itself fires is swallowed.
  t.on["P:pointerdown"]({ button: 0, clientX: 200, pointerId: 2 });
  t.on["P:pointerup"]({ clientX: 100, pointerId: 2, timeStamp: 6000 });
  assert.equal(t.tap(6010), true);
});

test("scene: each update draws once; opening draws once; an unchanged open/close is a no-op", () => {
  let draws = 0;
  const ctx = { S: {}, HQ: {}, drawScene: () => draws++, updateLamp() {} };
  vm.createContext(ctx);
  const code = slice(sceneSrc22, "export function updateScene(", "\n}\n\nexport function setSceneOpen") + "\n}\n" +
    sceneSrc22.slice(sceneSrc22.indexOf("export function setSceneOpen("));
  vm.runInContext("var on = false, latestCtx = null, builtKey = '';" + code.replace(/export function/g, "function") + "globalThis.__s = { updateScene, setSceneOpen };", ctx);
  const { updateScene, setSceneOpen } = ctx.__s;
  // app.js renderScene(): updateScene(...) then setSceneOpen(state.sceneOpen)
  const render = (open) => { updateScene({ theme: null }); setSceneOpen(open); };
  render(true);
  assert.equal(draws, 1, "opening");
  render(true);
  assert.equal(draws, 2, "an update while open must draw once, not twice");
  render(false);
  assert.equal(draws, 3, "the closing update draws once while still open");
  render(false);
  assert.equal(draws, 3, "updates while closed never draw");
});

test("scene backdrop: a failed fetch is retried later; a 404 is cached as no backdrop", async () => {
  const run = async (respond) => {
    const timers = [];
    let fetches = 0;
    const ctx = { on: false, latestCtx: null, drawScene() {}, Promise, Error, setTimeout: (f) => timers.push(f), fetch: null };
    vm.createContext(ctx);
    vm.runInContext(slice(sceneSrc22, "const rawBackdrops", "function hashStr(") + "globalThis.__g = getBackdrop;", ctx);
    const f = async () => { fetches++; return respond(fetches); };
    ctx.__g("bush", f);
    await new Promise((r) => setTimeout(r, 5));
    timers.forEach((t) => t());
    const svg = ctx.__g("bush", f);
    await new Promise((r) => setTimeout(r, 5));
    return { fetches, svg, after: ctx.__g("bush", f) };
  };
  const flaky = await run((n) => (n === 1 ? Promise.reject(new Error("offline")) : { ok: true, text: async () => "<svg viewBox=\"0 0 1 1\"></svg>" }));
  assert.equal(flaky.fetches, 2, "network failure must allow a retry");
  assert.match(flaky.after, /^<svg/);
  const five = await run((n) => (n === 1 ? { ok: false, status: 503 } : { ok: true, text: async () => "<svg></svg>" }));
  assert.equal(five.fetches, 2, "a 5xx must allow a retry");
  const missing = await run(() => ({ ok: false, status: 404 }));
  assert.equal(missing.fetches, 1, "a pack with no scene.svg is not refetched");
});

test("issue numbers rendered into scene and lane HTML go through esc()", () => {
  assert.ok(sceneSrc22.includes('data-scene-issue="${esc(qi.issue)}"') && sceneSrc22.includes("<span>#${esc(qi.issue)}"));
  assert.ok(!/\$\{qi\.issue\}/.test(sceneSrc22), "raw qi.issue in scene HTML");
  const laneHtmlSrc = slice(appSrc, "function laneHeadHtml(", "function doneSectionHtml(") +
    slice(appSrc, "function renderLanes(", "function openSheet(");
  assert.ok(
    laneHtmlSrc.includes('<b>${esc(disp.repo)}</b> <span class="m">·</span> <b>#${esc(disp.issue)}</b>') &&
      !/\$\{(?:l|disp)\.issue\}/.test(laneHtmlSrc),
    "lane issue numbers go through esc()",
  );
});

test("loopInfo: checks ↔ review loop count from round or failed heads, against max_rounds", () => {
  const st = { repos: [{ name: "a", max_rounds: 8 }] };
  assert.equal(pure.loopInfo(null, st), null);
  assert.equal(pure.loopInfo({ repo: "a", stage: "review", round: 1 }, st), null, "first round: no loop");
  assert.equal(pure.loopInfo({ repo: "a", stage: "impl" }, st), null);
  assert.deepEqual({ ...pure.loopInfo({ repo: "a", stage: "fix", round: 5 }, st) }, { n: 5, max: 8, out: false }, "repo max_rounds, not /3");
  assert.deepEqual({ ...pure.loopInfo({ repo: "b", stage: "review", round: 3 }, st) }, { n: 3, max: 3, out: true }, "drover default without max_rounds");
  assert.deepEqual({ ...pure.loopInfo({ repo: "a", stage: "review", round: 1, failed_heads: ["x", "y"] }, st) }, { n: 3, max: 8, out: false }, "failed heads count as rounds");
  assert.equal(pure.loopInfo({ repo: "a", stage: "merged", round: 4 }, st).n, 4, "merged entries keep their loop count");
});

test("stepper html: loop pill sits on checks, before the arrow to review", () => {
  const { g } = sheetSandbox();
  const st = pure.workflowSteps({ stage: "fix", last_verdict: "FAIL: x" }, { checks: "pass" });
  const html = g.stepperHtml(st, { n: 5, max: 8, out: false });
  assert.match(html, /data-step="checking" data-step-status="todo">checks<\/span><span class="wf-loop" data-loop="5\/8" title="checks ↔ review: round 5 of 8">↻ ×5\/8<\/span><i class="wf-a" aria-hidden="true">→<\/i><span class="wf-s wf-fail" data-step="review"/);
  assert.match(g.stepperHtml(st, { n: 3, max: 3, out: true }), /class="wf-loop wf-loop-out" data-loop="3\/3"/, "spent rounds warn");
  assert.ok(!g.stepperHtml(st).includes("wf-loop"), "no loop, no pill");
  const css = fs.readFileSync(path.join(process.cwd(), "dist/index.html"), "utf8");
  assert.match(css, /\.wf-loop\{[^}]*white-space:nowrap/, "pill never splits; .wf wraps on narrow widths");
  assert.match(css, /\.wf\{[^}]*flex-wrap:wrap/);
});

function issueSheetSandbox(st) {
  const s = sheetSandbox(st);
  vm.runInContext(slice(appSrc, "function openIssueSheet(", "async function loadIssueGates("), s.ctx);
  const calls = [];
  let sheet = null;
  const els = new Map();
  const el = (id) => {
    if (!els.has(id)) {
      const m = sheet.html.match(new RegExp(`<[a-z]+ [^>]*id="${id}"[^>]*>`));
      if (!m) return null;
      const on = {};
      const cls = new Set();
      els.set(id, {
        hidden: / hidden/.test(m[0]), value: (m[0].match(/value="([^"]*)"/) || [])[1] || "", focused: false, attrs: {},
        classList: { add: (c) => cls.add(c), remove: (c) => cls.delete(c), contains: (c) => cls.has(c) },
        addEventListener: (k, f) => { on[k] = f; }, click: () => on.click?.(), setAttribute(k, v) { this.attrs[k] = v; },
        focus() { this.focused = true; }, offsetWidth: 1,
      });
    }
    return els.get(id);
  };
  const root = { querySelector: (sel) => (sel.startsWith("#") ? el(sel.slice(1)) : null), querySelectorAll: () => [] };
  Object.assign(s.ctx, {
    openSheet: (title, html, bind) => { sheet = { title, html }; bind(root); },
    queueAction: async (...a) => { calls.push(a); return true; },
    closeSheet() {}, loadIssueGates() {}, renderQueue() {}, api: async () => ({}), showToast() {}, refresh() {},
  });
  return { open: (it, f) => { els.clear(); s.ctx.openIssueSheet(it, f); return sheet; }, el, calls, ctx: s.ctx };
}

test("issue sheet: queued issues get top, park, block, remove and filter; block opens the blocked-by editor", async () => {
  const sb = issueSheetSandbox({
    status: { repos: [{ name: "a", max_rounds: 6 }], open_asks: [] },
    queue: [{ repo: "a", issue: 1, stage: "queued", position: 1 }, { repo: "a", issue: 2, stage: "review", position: 2, round: 4, pr_number: 7 }],
    events: [],
  });
  const it = { repo: "a", number: 2, title: "t" };
  const { html } = sb.open(it);
  const bar = html.split('<div class="bar">')[1].split("</div>")[0];
  assert.deepEqual([...bar.matchAll(/id="(iss-[\w-]+)"/g)].map((m) => m[1]), ["iss-top", "iss-park", "iss-block", "iss-unqueue", "iss-filter-repo"]);
  assert.match(bar, /<span>move to top<\/span>[\s\S]*<span>park<\/span>[\s\S]*<span>block<\/span>[\s\S]*<span>remove from queue<\/span>[\s\S]*<span>filter a<\/span>/);
  assert.match(html, /<div class="fd blk" id="iss-blk" hidden>[\s\S]*id="iss-blockers"[\s\S]*id="iss-blockers-save"/, "no blockers: editor collapsed");
  assert.match(html, /data-loop="4\/6"[^>]*>↻ ×4\/6</, "stepper shows the loop against repo max_rounds");

  sb.el("iss-block").click();
  assert.equal(sb.el("iss-blk").hidden, false, "block expands the editor");
  assert.ok(sb.el("iss-blk").classList.contains("hl"), "and highlights it");
  assert.ok(sb.el("iss-blockers").focused, "and focuses the input");
  assert.equal(sb.el("iss-block").attrs["aria-expanded"], "true");

  sb.el("iss-blockers").value = "#9, 3 2";
  sb.el("iss-blockers-save").click();
  sb.el("iss-top").click();
  sb.el("iss-park").click();
  sb.el("iss-unqueue").click();
  await new Promise((r) => setImmediate(r));
  assert.deepEqual(JSON.parse(JSON.stringify(sb.calls)), [
    ["blockers", "a", 2, { blockers: [3, 9] }],
    ["top", "a", 2, null],
    ["park", "a", 2, null],
    ["remove", "a", 2, null],
  ]);
  sb.el("iss-filter-repo").click();
  assert.equal(sb.ctx.state.repoFilter, "a");

  const first = sb.open({ repo: "a", number: 1, title: "t" });
  assert.ok(!first.html.includes('id="iss-top"'), "already first in repo: no move to top");
  assert.ok(!first.html.includes("wf-loop"), "first round: no loop pill");
  sb.ctx.state.queue[0].stage = "parked";
  sb.ctx.state.queue[0].blocked_by = [5];
  const parked = sb.open({ repo: "a", number: 1, title: "t" });
  assert.match(parked.html, /id="iss-park" type="button"><span>unpark<\/span>/);
  assert.match(parked.html, /<div class="fd blk" id="iss-blk">/, "existing blockers: editor open");
  assert.match(parked.html, /value="5"/);

  const backlog = sb.open({ repo: "a", number: 3, title: "t" });
  assert.ok(backlog.html.includes('id="iss-enqueue"') && !/iss-(block|park|top|unqueue)"/.test(backlog.html), "unqueued: enqueue only");

  const css = fs.readFileSync(path.join(process.cwd(), "dist/index.html"), "utf8");
  assert.match(css, /\.fd\.blk input\{min-width:0\}/, "input can shrink so [set] never clips");
  assert.match(css, /\.fd\.blk>button\{flex:none\}/);
});

// ---- #34: rail focus on hover and tap ----
function dagDom(rows) {
  const cls = () => { const s = new Set(); return { s, add: (...c) => c.forEach((x) => s.add(x)), remove: (...c) => c.forEach((x) => s.delete(x)), contains: (c) => s.has(c) }; };
  const el = (attrs) => ({ ...attrs, classList: cls(), closest(sel) { return sel === "[data-dag-i]" && this.dataset?.dagI != null ? this : null; } });
  const rowEls = rows.map((key, i) => el({ dataset: { dagI: String(i), moKey: key }, getBoundingClientRect: () => ({ top: i * 40, height: 40 }) }));
  let svgEls = [];
  const on = {};
  const host = {
    classList: cls(), clientWidth: 390, scrollHeight: rows.length * 40, style: { setProperty() {}, removeProperty() {} },
    getBoundingClientRect: () => ({ top: 0 }),
    addEventListener: (t, f) => { on[t] = f; },
    insertAdjacentHTML: (_, html) => {
      svgEls = [...html.matchAll(/<(path|circle) ([^>]*)>/g)].map((m) => {
        const a = Object.fromEntries([...m[2].matchAll(/([\w-]+)="([^"]*)"/g)].map((x) => [x[1], x[2]]));
        return el({ attrs: a });
      });
    },
    querySelector(sel) {
      let m = sel.match(/^\[data-dag-i="(\d+)"\]$/);
      if (m) return rowEls[Number(m[1])];
      m = sel.match(/^\.dag \[data-dag-node="(\d+)"\]$/);
      if (m) return svgEls.find((e) => e.attrs["data-dag-node"] === m[1]) || null;
      return null;
    },
    querySelectorAll(sel) {
      if (sel === "[data-dag-i]") return rowEls;
      if (sel.startsWith(".dag-me")) return [...rowEls, ...svgEls].filter((e) => ["dag-me", "dag-up", "dag-down", "hl"].some((c) => e.classList.contains(c)));
      const want = [...sel.matchAll(/\[(data-dag-[a-z]+)="(\d+)"\]/g)].map((x) => [x[1], x[2]]);
      return svgEls.filter((e) => want.some(([k, v]) => e.attrs[k] === v));
    },
  };
  return { host, rowEls, svg: () => svgEls, on };
}

test("rail focus (#34): hover brightens only direct blockers/dependents; a tap keeps focus after the finger lifts", () => {
  // 0:#1  1:#2(<-1)  2:#3(<-2)  3:#4 unrelated chain  4:#5(<-4)
  const keys = ["a#1", "a#2", "a#3", "a#4", "a#5"];
  const dom = dagDom(keys);
  const ctx = { $: () => dom.host, Element: Object, Number, Math, String, Set, Map, Array, Object, Infinity };
  vm.createContext(ctx);
  vm.runInContext(slice(appSrc, "// --- pure:begin", "// --- pure:end") + slice(appSrc, "let dagObserver", "function queueEntry(") +
    "globalThis.__d = { bindDag, setState: (s) => { state = s; } }; var state;", ctx);
  ctx.__d.setState({ dag: ctx.dagLayout([R(1), R(2, [1]), R(3, [2]), R(4), R(5, [4])]), dagFocus: "" });
  ctx.__d.bindDag();
  const lit = () => dom.svg().filter((e) => e.classList.contains("hl")).map((e) => e.attrs["data-dag-node"] ?? `${e.attrs["data-dag-from"]}>${e.attrs["data-dag-to"]}`).sort();
  const rowCls = () => dom.rowEls.map((r) => ["dag-me", "dag-up", "dag-down"].find((c) => r.classList.contains(c)) || "-").join(" ");

  dom.on.pointerover({ pointerType: "mouse", target: dom.rowEls[1] });
  assert.ok(dom.host.classList.contains("dag-hl"));
  assert.equal(rowCls(), "dag-up dag-me dag-down - -");
  assert.deepEqual(lit(), ["0", "0>1", "1", "1>2", "2"], "unrelated chain #4 -> #5 stays dim");
  dom.on.pointerleave({ pointerType: "mouse" });
  assert.ok(!dom.host.classList.contains("dag-hl"));
  assert.deepEqual(lit(), []);

  dom.on.pointerover({ pointerType: "touch", target: dom.rowEls[4] });
  assert.deepEqual(lit(), [], "touch ignores hover");
  dom.on.pointerdown({ pointerType: "touch", target: dom.rowEls[4] });
  dom.on.pointerleave({ pointerType: "touch" });
  assert.equal(rowCls(), "- - - dag-up dag-me");
  assert.deepEqual(lit(), ["3", "3>4", "4"]);
  assert.equal(ctx.state.dagFocus, "a#5");

  ctx.__d.bindDag();
  assert.equal(rowCls(), "- - - dag-up dag-me", "a redraw keeps the tapped row focused");
});

// ---- #45: unwrap nested Shed provider groups, compact 1-line strip, Settings [limits] + T3-style Limits sheet ----
const NOW45 = 1_800_000_000;
const NESTED_STATUS = {
  heavy: { active: 0, max: 2, holders: [] },
  accounts: [
    {
      provider: "antigravity-acp",
      active: "work",
      rotation: ["work", "backup"],
      accounts: [
        { name: "work", state: "signed_in", max_used_pct: 0, runs: 8, ending: false, windows: [{ id: "quota", used_pct: 0, resets_at: NOW45 + 4 * 3600 + 28 * 60 }] },
        { name: "backup", state: "signed_in", max_used_pct: 60, runs: 0, ending: true },
        { name: "default", state: "signed_out", max_used_pct: 100, runs: 0, ending: false },
      ],
    },
    {
      provider: "claude",
      active: "guyjrt",
      rotation: ["guyjrt", "jk"],
      accounts: [
        { name: "default", state: "signed_out", max_used_pct: 100, runs: 0, ending: false },
        { name: "guyjrt", state: "signed_in", max_used_pct: 88, runs: 6, ending: false, windows: [{ id: "7d", used_pct: 88, resets_at: NOW45 + 5 * 86400 + 4 * 3600 }] },
        { name: "jk", state: "signed_in", max_used_pct: 100, runs: 0, ending: false },
      ],
    },
    {
      provider: "codex",
      active: "guyjrt",
      rotation: ["guyjrt"],
      accounts: [
        { name: "guyjrt", state: "signed_in", max_used_pct: 0, runs: 1, ending: false, windows: [{ id: "7d", used_pct: 0, resets_at: NOW45 + 6 * 86400 }] },
      ],
    },
    {
      provider: "gemini",
      active: "",
      rotation: [],
      accounts: [
        { name: "default", state: "signed_out", max_used_pct: 0, runs: 0, ending: false },
      ],
    },
  ],
  repos: [],
  open_asks: [],
};

test("#45: shedAccountGroups unwraps nested provider groups with short labels, % left, active, runs, ending and windows", () => {
  assert.equal(pure.providerShort("antigravity"), "agy");
  assert.equal(pure.providerShort("antigravity-acp"), "agy");
  assert.equal(pure.providerShort("claude"), "claude");
  assert.equal(pure.providerShort("codex"), "codex");
  assert.equal(pure.providerShort("gemini"), "gemini");
  assert.equal(pure.providerTitle("antigravity-acp"), "Antigravity");
  assert.equal(pure.quotaTone(100), "g");
  assert.equal(pure.quotaTone(50), "g");
  assert.equal(pure.quotaTone(49), "a");
  assert.equal(pure.quotaTone(15), "a");
  assert.equal(pure.quotaTone(14), "r");
  assert.equal(pure.quotaTone(0), "r");

  const groups = pure.shedAccountGroups(NESTED_STATUS);
  assert.deepEqual(groups.map((g) => `${g.short}:${g.lead?.account ?? "-"}:${g.lead?.leftPct ?? "-"}:out=${g.signedOut.length}`), [
    "agy:work:100:out=1",
    "claude:guyjrt:12:out=1",
    "codex:guyjrt:100:out=0",
    "gemini:-:-:out=1",
  ]);
  const claude = groups[1];
  assert.equal(claude.lead.active, true);
  assert.equal(claude.lead.runs, 6);
  assert.equal(claude.lead.windows[0].durationSecs, 7 * 86400);
  assert.equal(groups[0].signedIn[1].ending, true);
  assert.equal(groups[0].signedIn[1].leftPct, 40);
  // Flat shedAccounts still returns every unwrapped account across all groups.
  assert.equal(pure.shedAccounts(NESTED_STATUS).length, 8);
  // Highest-headroom signed-in account wins when group.active is unset.
  const noAct = pure.shedAccountGroups({
    accounts: [{ provider: "claude", active: "", accounts: [
      { name: "low", state: "signed_in", max_used_pct: 80 },
      { name: "high", state: "signed_in", max_used_pct: 30 },
    ] }],
  });
  assert.deepEqual([noAct[0].lead.account, noAct[0].lead.leftPct], ["high", 70]);
});

test("#45: fmtResetIn and paceLeftPct format countdowns and linear pace ticks accurately", () => {
  assert.equal(pure.fmtResetIn(NOW45 + 5 * 86400 + 4 * 3600, NOW45), "resets in 5d 4h");
  assert.equal(pure.fmtResetIn(NOW45 + 3 * 86400, NOW45), "resets in 3d");
  assert.equal(pure.fmtResetIn(NOW45 + 4 * 3600 + 28 * 60, NOW45), "resets in 4h 28m");
  assert.equal(pure.fmtResetIn(NOW45 + 2 * 3600, NOW45), "resets in 2h");
  assert.equal(pure.fmtResetIn(NOW45 + 12 * 60, NOW45), "resets in 12m");
  assert.equal(pure.fmtResetIn(NOW45 + 30, NOW45), "resets in <1m");
  assert.equal(pure.fmtResetIn(NOW45 - 60, NOW45), "resets soon");
  assert.equal(pure.fmtResetIn(NOW45 - 7200, NOW45), "", "stale past timestamp omitted");
  assert.equal(pure.fmtResetIn(null, NOW45), "");

  assert.equal(pure.paceLeftPct({ resetsAt: NOW45 + 3.5 * 86400, durationSecs: 7 * 86400 }, NOW45), 50);
  assert.equal(pure.paceLeftPct({ resetsAt: NOW45 + 1 * 86400, durationSecs: 7 * 86400 }, NOW45), 14);
  assert.equal(pure.paceLeftPct({ resetsAt: NOW45 + 4 * 3600, durationSecs: null }, NOW45), null, "unknown duration: no pace tick");
  assert.equal(pure.paceLeftPct({ resetsAt: NOW45 - 10, durationSecs: 3600 }, NOW45), null, "past reset: no pace tick");
});

test("#45: compact [lanes] strip renders heavy slots + color-coded provider % left + chevron from nested status", () => {
  const { t, g, host } = sheetSandbox({ status: NESTED_STATUS });
  t.renderLanes();
  const strip = host.innerHTML.split("data-hoststrip")[1].split("</button>")[0];
  assert.ok(!strip.includes("\n"), "single terminal line");
  const text = strip.replace(/<[^>]+>/g, "").replace(/^[^>]*>/, "");
  assert.equal(text, "heavy 0/2 · agy 100% · claude 12% · codex 100%▸");
  assert.match(strip, /class="g" data-strip-provider="agy" data-strip-left="100">agy 100%</);
  assert.match(strip, /class="r" data-strip-provider="claude" data-strip-left="12">claude 12%</);
  assert.match(strip, /class="g" data-strip-provider="codex" data-strip-left="100">codex 100%</);
  assert.ok(!strip.includes("gemini"), "all-signed-out provider stays out of the compact strip");

  // Amber tier (15-49% left)
  const amber = g.hostStripHtml({ accounts: [{ provider: "claude", active: "a", accounts: [{ name: "a", state: "signed_in", max_used_pct: 65 }] }] });
  assert.match(amber, /class="a" data-strip-provider="claude" data-strip-left="35">claude 35%</);

  // All-signed-out fallback: never blank when accounts exist
  const allOut = g.hostStripHtml({ accounts: [{ provider: "gemini", accounts: [{ name: "default", state: "signed_out" }] }] });
  assert.match(allOut, /class="r" data-strip-provider="gemini">gemini signed out</);
});

test("#45: Limits & Barn sheet shows provider cards, segmented bars, pace tick, reset countdowns, badges and collapsed signed-out rows", () => {
  const { g } = sheetSandbox();
  const html = g.hostSheetHtml(NESTED_STATUS, NOW45);
  assert.ok(html.indexOf("data-sheet-limits") < html.indexOf("data-sheet-heavy"), "heavy slots sit cleanly below provider limits");

  const card = (p) => html.split(`data-lim-provider="${p}"`)[1].split("</section>")[0];
  // Antigravity card: active work 100% left, 8 runs, quota countdown without pace tick, backup ending 40% amber, 1 signed-out collapsed
  const agy = card("agy");
  assert.match(agy, /<b>Antigravity<\/b> <span class="m">· work<\/span><\/span><span class="lim-val g" data-lim-summary="100">100% left</);
  assert.match(agy, /data-acct="antigravity-acp\/work"[\s\S]*data-acct-active>\* active<[\s\S]*data-acct-runs>8 runs<[\s\S]*class="lim-fill g" style="width:100%"[\s\S]*data-lim-reset>resets in 4h 28m</);
  assert.ok(!agy.includes("data-lim-pace"), "quota window without duration omits pace tick");
  assert.match(agy, /data-acct="antigravity-acp\/backup"[\s\S]*data-acct-ending>ending<[\s\S]*class="lim-fill a" style="width:40%"/);
  assert.match(agy, /<details class="lim-out" data-lim-signed-out><summary><span class="lim-tw">▸<\/span> signed out \(1\)<\/summary>/);
  assert.ok(!/<details[^>]* open/.test(agy), "signed_out starts collapsed");

  // Claude card: active guyjrt 12% left red, 6 runs, 7d pace tick (~74%), resets in 5d 4h
  const claude = card("claude");
  assert.match(claude, /<b>Claude<\/b> <span class="m">· guyjrt<\/span><\/span><span class="lim-val r" data-lim-summary="12">12% left</);
  assert.match(claude, /data-acct-runs>6 runs</);
  assert.match(claude, /class="lim-fill r" style="width:12%"/);
  assert.match(claude, /data-lim-pace="74"[^>]*style="left:74%"|style="left:74%" data-lim-pace="74"/);
  assert.match(claude, /data-lim-reset>resets in 5d 4h</);

  // Codex card: singular "1 run", no signed_out details
  const codex = card("codex");
  assert.match(codex, /data-acct-runs>1 run</);
  assert.ok(!codex.includes("data-lim-signed-out"));

  // Multi-window account + explicit duration_secs + XSS escaping
  const multiHtml = g.hostSheetHtml({
    accounts: [{
      provider: "<prov>",
      active: "<acc>",
      accounts: [{
        name: "<acc>",
        state: "signed_in",
        runs: 2,
        windows: [
          { id: "5h", used_pct: 30, resets_at: NOW45 + 2 * 3600 + 30 * 60 },
          { id: "custom", used_pct: 90, resets_at: NOW45 + 3600, duration_secs: 7200 },
        ],
      }],
    }],
  }, NOW45);
  assert.ok(!/<prov>|<acc>/.test(multiHtml), "provider and account names escaped");
  assert.match(multiHtml, /data-lim-win="5h"[\s\S]*resets in 2h 30m[\s\S]*data-win-left="70">70% left<[\s\S]*data-lim-pace="50"/);
  assert.match(multiHtml, /data-lim-win="custom"[\s\S]*resets in 1h[\s\S]*data-win-left="10">10% left<[\s\S]*data-lim-pace="50"/);
});

test("#45: Settings sheet includes a [limits] entry that opens the Limits & Barn sheet from any tab", () => {
  const s = sheetSandbox({ status: NESTED_STATUS });
  let opened = null;
  let hostOpened = 0;
  const on = {};
  const btn = { addEventListener: (k, f) => { on[k] = f; } };
  const root = { querySelector: (sel) => (sel === "[data-open-limits]" ? btn : null), querySelectorAll: () => [] };
  Object.assign(s.ctx, {
    PACKS: ["farm", "terminal"], SCHEMES: [{ id: "clean-dark", label: "Clean dark" }],
    window: {}, pushSupported: () => false, pushLabel: () => "",
    openSheet: (title, html, bind) => { opened = { title, html }; bind?.(root); },
    openHostSheet: () => { hostOpened++; },
    closeSheet() {}, applyPack() {}, applyScheme() {},
  });
  vm.runInContext(slice(appSrc, "function openSettingsSheet(", "// Web Push opt-in"), s.ctx);
  s.ctx.openSettingsSheet();
  assert.equal(opened.title, "settings");
  assert.match(opened.html, /<button type="button" data-open-limits><span>limits<\/span><\/button>/);
  assert.match(opened.html, /data-settings-limits>[\s\S]*agy 100%[\s\S]*claude 12%[\s\S]*codex 100%/);
  on.click();
  assert.equal(hostOpened, 1, "tapping [limits] inside Settings opens the Limits & Barn sheet");
});

test("#45: index.html includes responsive 390px-safe CSS for the compact strip and Limits sheet", () => {
  const html = fs.readFileSync(path.join(process.cwd(), "dist/index.html"), "utf8");
  assert.match(html, /\.hoststrip\{[^}]*box-sizing:border-box/);
  assert.match(html, /\.hoststrip>span\{[^}]*min-width:0[^}]*overflow:hidden[^}]*text-overflow:ellipsis/);
  assert.match(html, /\.lim-card\{[^}]*box-sizing:border-box;width:100%/);
  assert.match(html, /\.lim-track\{[^}]*position:relative[^}]*overflow:hidden/);
  assert.match(html, /\.lim-pace\{[^}]*position:absolute/);
  assert.match(html, /\.lim-top\{[^}]*flex-wrap:wrap/);
});

// ---- #53: Ratchet S3 Setup / Gaps screen (GET /api/v1/setup, repo/tool gaps, linked issues, 1-tap refresh) ----
const NOW53 = Math.floor(Date.now() / 1000);
const SETUP_PAYLOAD = {
  scanned_at: NOW53 - 180,
  repos: [
    {
      repo: "drover",
      scanned_at: NOW53 - 180,
      gaps: [
        {
          id: "gatekeeper-holds",
          gap: "no [law] gate names a holds file",
          fix: "add holds = [...] to each [law]",
          scope: "repo",
          required: true,
          feature: "gatekeeper",
          issue: 97,
          issue_url: "http://127.0.0.1:7781/api/v1/repos/drover/issues/97",
        },
        {
          id: "speed-app-recipe",
          gap: "no .drover/ratchet/speed-app.toml recipe",
          fix: "add .drover/ratchet/speed-app.toml",
          scope: "repo",
          required: false,
          feature: "ratchet",
        },
        {
          id: "already-fixed",
          gap: "closed gap should be hidden",
          fix: "none",
          scope: "repo",
          required: true,
          status: "closed",
        },
      ],
    },
    {
      repo: "cooee",
      scanned_at: NOW53 - 300,
      gaps: [
        {
          id: "r2-secret",
          gap: "missing secret: R2_BACKUP_KEY",
          fix: "set R2_BACKUP_KEY in drover.toml secrets",
          scope: "repo",
          required: true,
          feature: "secrets",
        },
        {
          id: "gatekeeper:mutants",
          gap: "cargo-mutants recipe needs `mutants` in setup",
          fix: "release gatekeeper with it",
          scope: { Tool: { tool: "gatekeeper", fleet: "gatekeeper" } },
          required: true,
          feature: "gatekeeper",
          issue: { repo: "gatekeeper", number: 14, url: "http://127.0.0.1:7781/api/v1/repos/gatekeeper/issues/14" },
        },
      ],
    },
    {
      repo: "drover-ui",
      scanned_at: NOW53 - 120,
      gaps: [],
    },
  ],
};

test("#53: normalizeSetup parses repo-grouped, flat, tool-scoped, status.setup and setup-scanned event shapes", () => {
  // Absent everywhere -> unavailable
  const none = pure.normalizeSetup(null);
  assert.deepEqual([none.available, none.total, none.groups.length], [false, 0, 0]);

  // Repo-grouped payload from GET /api/v1/setup
  const s = pure.normalizeSetup(SETUP_PAYLOAD, {
    issues: [{ repo: "cooee", number: 41, title: "setup: cooee r2-secret", state: "open", url: "http://127.0.0.1:7781/api/v1/repos/cooee/issues/41" }],
  });
  assert.equal(s.available, true);
  assert.equal(s.scannedRepos, 3, "counts scanned healthy repos too");
  assert.equal(s.total, 4, "closed gap excluded");
  assert.equal(s.required, 3);
  assert.equal(s.optional, 1);
  assert.equal(s.toolCount, 1);
  assert.deepEqual(s.groups.map((g) => `${g.repo}:${g.required}/${g.optional}`), ["cooee:2/0", "drover:1/1"]);
  // Auto-matched open `setup: <repo> <id>` issue when API omits `issue`
  const r2 = s.groups[0].gaps.find((g) => g.id === "r2-secret");
  assert.deepEqual([r2.status, r2.issue?.repo, r2.issue?.number], ["filed", "cooee", 41]);
  // Serde Tool scope keeps targetFleet and cross-repo linked issue
  const gkTool = s.groups[0].gaps.find((g) => g.id === "gatekeeper:mutants");
  assert.deepEqual([gkTool.scope, gkTool.tool, gkTool.targetFleet, gkTool.issue?.repo, gkTool.issue?.number], ["tool", "gatekeeper", "gatekeeper", "gatekeeper", 14]);
  // Optional gap gets status `optional`
  const opt = s.groups[1].gaps.find((g) => g.id === "speed-app-recipe");
  assert.deepEqual([opt.required, opt.status, opt.issue], [false, "optional", null]);

  // Flat gaps + tool_gaps + dedupe + string `repo#num` issue
  const flat = pure.normalizeSetup({
    gaps: [
      { repo: "a", id: "hook", gap: "missing post-receive hook", fix: "install hook", feature: "hooks", issue: "a#7" },
      { repo: "a", id: "hook", gap: "missing post-receive hook", fix: "install hook", feature: "hooks", issue: "a#7" },
    ],
    tool_gaps: [{ tool: "shed", gap: "has no setup --json", fix: "add subcommand" }],
  });
  assert.equal(flat.total, 2, "duplicate gap deduped");
  assert.equal(flat.toolCount, 1);
  assert.deepEqual(flat.groups.map((g) => g.repo), ["a", "tool:shed"]);
  assert.equal(flat.groups[0].gaps[0].issue?.number, 7);

  // Healthy empty payload -> available: true, 0 gaps
  const healthy = pure.normalizeSetup({ repos: [{ repo: "drover", gaps: [] }, { repo: "drover-ui", gaps: [] }] });
  assert.deepEqual([healthy.available, healthy.total, healthy.scannedRepos, healthy.groups.length], [true, 0, 2, 0]);

  // Fallback to status.setup and to newest setup-scanned event per repo
  const fromStatus = pure.normalizeSetup(null, { status: { setup: { gaps: [{ repo: "x", gap: "g1", fix: "f1" }] } } });
  assert.deepEqual([fromStatus.available, fromStatus.total, fromStatus.groups[0].repo], [true, 1, "x"]);

  const fromEvents = pure.normalizeSetup(null, {
    events: [
      { seq: 1, kind: "setup-scanned", repo: "drover", ts: 100, data: { gaps: [{ id: "old", gap: "old gap" }] } },
      { seq: 2, kind: "setup-scanned", repo: "drover", ts: 200, data: { gaps: [{ id: "new", gap: "new gap", required: true }] } },
    ],
  });
  assert.deepEqual([fromEvents.available, fromEvents.total, fromEvents.gaps[0].id], [true, 1, "new"]);

  // Filter helper
  assert.deepEqual(pure.filterSetupGroups(s, "required").map((g) => `${g.repo}:${g.gaps.length}`), ["cooee:2", "drover:1"]);
  assert.deepEqual(pure.filterSetupGroups(s, "tool").map((g) => `${g.repo}:${g.gaps.length}`), ["cooee:1"]);
});

test("#53: setupBadgeHtml hides when unavailable, shows clean `0 gaps` when healthy, and renders in Queue + Lanes", () => {
  const { g, t, host, ctx } = sheetSandbox();
  assert.equal(g.setupBadgeHtml(null), "");
  assert.equal(g.setupBadgeHtml(pure.normalizeSetup(null)), "");

  const healthy = pure.normalizeSetup({ repos: [{ repo: "drover", gaps: [] }] });
  const okBadge = g.setupBadgeHtml(healthy);
  assert.match(okBadge, /class="setup-btn ok" data-open-setup data-setup-count="0"[^>]*><span>0 gaps<\/span>/);

  const open = pure.normalizeSetup(SETUP_PAYLOAD);
  const warnBadge = g.setupBadgeHtml(open);
  assert.match(warnBadge, /class="setup-btn warn" data-open-setup data-setup-count="4"[^>]*><span>setup · 4 gaps<\/span>/);

  const singleOpt = pure.normalizeSetup({ gaps: [{ repo: "a", gap: "opt", required: false }] });
  assert.match(g.setupBadgeHtml(singleOpt), /class="setup-btn" data-open-setup data-setup-count="1"[^>]*><span>setup · 1 gap<\/span>/);

  // Queue and Lanes tabs render the badge when available
  ctx.state.setup = open;
  t.renderQueue();
  assert.match(host.innerHTML, /data-open-setup data-setup-count="4"[^>]*><span>setup · 4 gaps<\/span>/);
  t.renderLanes();
  assert.match(host.innerHTML, /data-open-setup data-setup-count="4"[^>]*><span>setup · 4 gaps<\/span>/);

  ctx.state.setup = healthy;
  t.renderQueue();
  assert.match(host.innerHTML, /data-open-setup data-setup-count="0"[^>]*><span>0 gaps<\/span>/);
});

test("#53: setupSheetHtml renders repo-grouped gaps with status, linked issue, fix, filters, 1-tap refresh, healthy state and XSS escaping", () => {
  const { g } = sheetSandbox({
    status: {
      repos: [
        { name: "drover", provider: "anvil", slug: "drover", web_url: "http://127.0.0.1:7781/api/v1/repos/drover" },
        { name: "gatekeeper", provider: "anvil", slug: "gatekeeper", web_url: "http://127.0.0.1:7781/api/v1/repos/gatekeeper" },
      ],
      open_asks: [],
    },
  });
  const setup = pure.normalizeSetup(SETUP_PAYLOAD);
  const html = g.setupSheetHtml(setup);
  assert.match(html, /data-setup-sheet/);
  assert.match(html, /data-setup-badge="gaps">4 gaps</);
  assert.match(html, /<button type="button" data-setup-refresh><span>refresh<\/span><\/button>/);
  assert.match(html, /data-setup-filter="all"><span>all 4<\/span>/);
  assert.match(html, /data-setup-filter="required"><span>required 3<\/span>/);
  assert.match(html, /data-setup-filter="tool"><span>tool 1<\/span>/);
  // Grouped by repo: cooee card + drover card
  const cooeeCard = html.split('data-setup-repo="cooee"')[1].split("</section>")[0];
  assert.match(cooeeCard, /data-gap-status="open">open</);
  assert.match(cooeeCard, /data-gap-feature="secrets">secrets</);
  assert.match(cooeeCard, /data-gap-scope="tool">tool</);
  assert.match(cooeeCard, /<a class="lnk setup-iss" href="https:\/\/localhost:3443\/gatekeeper\/issues\/14" target="_blank" rel="noopener" data-gap-issue="gatekeeper#14">gatekeeper#14<\/a>/);
  assert.match(cooeeCard, /fix: release gatekeeper with it/);

  const droverCard = html.split('data-setup-repo="drover"')[1].split("</section>")[0];
  assert.match(droverCard, /data-gap-status="filed">filed</);
  assert.match(droverCard, /<a class="lnk setup-iss" href="https:\/\/localhost:3443\/drover\/issues\/97" target="_blank" rel="noopener" data-gap-issue="drover#97">#97<\/a>/);
  assert.match(droverCard, /data-gap-status="optional">optional</);

  // Busy refresh state disables button with aria-busy
  assert.match(g.setupSheetHtml(setup, { busy: true }), /data-setup-refresh aria-busy="true" disabled/);

  // Tool filter narrows to cooee only
  const toolOnly = g.setupSheetHtml(setup, { filter: "tool" });
  assert.ok(toolOnly.includes('data-setup-repo="cooee"') && !toolOnly.includes('data-setup-repo="drover"'));

  // Healthy 0-gaps state
  const okHtml = g.setupSheetHtml(pure.normalizeSetup({ repos: [{ repo: "drover", gaps: [] }] }));
  assert.match(okHtml, /data-setup-empty="healthy"[\s\S]*0 gaps[\s\S]*1 repo scanned/);

  // Unavailable state
  const unavailHtml = g.setupSheetHtml(pure.normalizeSetup(null));
  assert.match(unavailHtml, /data-setup-empty="unavailable"/);

  // XSS escaping across every API field
  const xss = pure.normalizeSetup({
    gaps: [{
      repo: "<repo>",
      id: "<id>",
      gap: "<img src=x onerror=alert(1)>",
      fix: "<script>bad()</script>",
      feature: "<feat>",
      scope: { Tool: { tool: "<tool>", fleet: "" } },
    }],
  });
  const xssHtml = g.setupSheetHtml(xss);
  assert.ok(!/<repo>|<id>|<img |<script>|<feat>|<tool>/.test(xssHtml), "all gap strings escaped");
  assert.ok(xssHtml.includes("&lt;img src=x onerror=alert(1)&gt;") && xssHtml.includes("&lt;script&gt;bad()&lt;/script&gt;"));
});

test("#53: Settings [setup] button and 1-tap refresh inside Setup sheet fetch /api/v1/setup and update view", async () => {
  const s = sheetSandbox({ status: { repos: [], open_asks: [] } });
  s.ctx.state.setup = pure.normalizeSetup(SETUP_PAYLOAD);
  const events = [];
  const clicks = {};
  const makeBtn = (key) => ({ addEventListener: (ev, fn) => { clicks[`${key}:${ev}`] = fn; } });
  const root = {
    querySelector: (sel) => (sel === "[data-open-setup]" ? makeBtn("settings-setup")
      : sel === "[data-setup-refresh]" ? makeBtn("refresh") : null),
    querySelectorAll: () => [],
  };
  let opened = null;
  let rendered = 0;
  let toasts = [];
  let fetchCalls = 0;
  let sheetHidden = false;
  Object.assign(s.ctx, {
    PACKS: ["farm"], SCHEMES: [{ id: "clean-dark", label: "Clean dark" }],
    window: {}, pushSupported: () => false, pushLabel: () => "",
    builds: { seen() {} },
    $: (sel) => (sel === "#sheet" ? { hidden: sheetHidden } : null),
    document: { querySelector: (sel) => (sel === "#sheet-body [data-setup-sheet]" ? {} : null) },
    fetch: async (url) => {
      fetchCalls++;
      assert.equal(url, "/api/v1/setup");
      return { ok: true, status: 200, headers: { get: () => null }, json: async () => ({ repos: [{ repo: "drover", gaps: [] }] }) };
    },
    openSheet: (title, html, bind) => { opened = { title, html }; events.push(title); bind?.(root); },
    openHostSheet() {}, openIssueSheet() {}, closeSheet() {}, applyPack() {}, applyScheme() {},
    renderAll: () => { rendered++; },
    showToast: (msg, tone) => { toasts.push(`${tone}:${msg}`); },
  });
  vm.runInContext(
    slice(appSrc, "async function fetchSetup(", "async function refresh(") +
    slice(appSrc, "function openSetupSheet(", "function openEventSheet(") +
    slice(appSrc, "function openSettingsSheet(", "// Web Push opt-in"),
    s.ctx,
  );

  // Settings sheet shows [setup] entry and opens Setup sheet
  s.ctx.openSettingsSheet();
  assert.match(opened.html, /<button type="button" data-open-setup><span>setup<\/span><\/button>/);
  assert.match(opened.html, /data-settings-setup>[\s\S]*4 gaps/);
  clicks["settings-setup:click"]();
  assert.equal(opened.title, "setup · 4 gaps");

  // 1-tap refresh re-fetches /api/v1/setup and updates to healthy 0 gaps
  await clicks["refresh:click"]();
  assert.equal(fetchCalls, 1);
  assert.equal(s.ctx.state.setup.total, 0);
  assert.equal(opened.title, "setup · 0 gaps");
  assert.match(opened.html, /data-setup-empty="healthy"[\s\S]*0 gaps/);
  assert.equal(rendered, 1);
  assert.deepEqual(toasts, ["g:setup refreshed · 0 gaps"]);
});

test("#53: eventSummary formats setup-scanned and gap-closed events; index.html has responsive Setup CSS and bumped app.js version", () => {
  const ctx = { trunc: (s, n) => String(s).slice(0, n), parseGates: pure.parseGates };
  vm.createContext(ctx);
  vm.runInContext(slice(appSrc, "function eventSummary(", "/** The logbook for the current filter") + "globalThis.__es = eventSummary;", ctx);
  const scan = ctx.__es({ kind: "setup-scanned", repo: "drover", data: { gaps: [{ id: "gatekeeper-holds" }, { id: "hooks" }] } });
  assert.deepEqual([scan.title, scan.tone], ["setup scan · 2 gaps", "warn"]);
  assert.match(scan.sub, /drover · gatekeeper-holds, hooks/);
  const clean = ctx.__es({ kind: "setup-scanned", repo: "drover", data: { gaps: [] } });
  assert.deepEqual([clean.title, clean.tone], ["setup scan · 0 gaps", ""]);
  const closed = ctx.__es({ kind: "gap-closed", repo: "drover", issue: 97, data: { item: "gatekeeper-holds", sha: "abcdef1234" } });
  assert.equal(closed.title, "gap closed · gatekeeper-holds");
  assert.equal(closed.sub, "drover#97 · @abcdef1");

  const html = fs.readFileSync(path.join(process.cwd(), "dist/index.html"), "utf8");
  assert.match(html, /\.setup-card\{[^}]*box-sizing:border-box;width:100%/);
  assert.match(html, /\.setup-bar\{[^}]*flex-wrap:wrap/);
  assert.match(html, /\.setup-top\{[^}]*flex-wrap:wrap/);
  const m = html.match(/\/app\.js\?v=(\d+)/);
  assert.ok(m && Number(m[1]) >= 24, `app.js cache buster >= 24 (got ${m?.[0]})`);
});

// ---- #48: rich lane telemetry & controls, Queue done 24h, backlog drawer, issue verdict sheet ----
const NOW48 = 1_800_100_000;

test("#48: formatting and laneTelemetry normalize rich LaneInfo fields and fall back gracefully", () => {
  assert.deepEqual([...pure.DONE_WINDOWS], [24, 72, 168]);
  assert.equal(pure.normalizeDoneHours(24), 24);
  assert.equal(pure.normalizeDoneHours("72"), 72);
  assert.equal(pure.normalizeDoneHours(168), 168);
  assert.equal(pure.normalizeDoneHours(999), 24);
  assert.equal(pure.doneWindowLabel(24), "24h");
  assert.equal(pure.doneWindowLabel(72), "72h");
  assert.equal(pure.doneWindowLabel(168), "7d");

  assert.equal(pure.fmtAge(NOW48 - 45, NOW48), "45s");
  assert.equal(pure.fmtAge(NOW48 - 12 * 60, NOW48), "12m");
  assert.equal(pure.fmtAge(NOW48 - (2 * 3600 + 15 * 60), NOW48), "2h 15m");
  assert.equal(pure.fmtAge(NOW48 - 3 * 3600, NOW48), "3h");
  assert.equal(pure.fmtAge(NOW48 - 2 * 86400, NOW48), "2d");
  assert.equal(pure.fmtAge(null, NOW48), "");

  assert.equal(pure.fmtTokS(42), "42 tok/s");
  assert.equal(pure.fmtTokS(8.54), "8.5 tok/s");
  assert.equal(pure.fmtTokS(123.7), "124 tok/s");
  assert.equal(pure.fmtTokS(0), "");
  assert.equal(pure.fmtTokS(null), "");

  assert.equal(pure.fmtBytes(512 * 1024 * 1024), "512M");
  assert.equal(pure.fmtBytes(1.5 * 1024 ** 3), "1.5G");
  assert.equal(pure.fmtBytes(64 * 1024), "64K");
  assert.equal(pure.fmtBytes(0), "");

  const full = pure.laneTelemetry({
    name: "drover-ui-48",
    repo: "drover-ui",
    issue: 48,
    role: "impl",
    state: "working",
    acp: "antigravity-acp",
    account: "work",
    model: "claude-opus-4-6",
    effort: "high",
    since: NOW48 - 780,
    tok_s: 36.4,
    rss_bytes: 640 * 1024 * 1024,
    cpu_pct: 47.6,
    branch: "drover/issue-48",
    pr_number: 52,
  }, null, NOW48);
  assert.deepEqual({ ...full }, {
    provider: "agy",
    account: "work",
    providerAccount: "agy/work",
    model: "claude-opus-4-6",
    effort: "high",
    tokS: "36.4 tok/s",
    age: "13m",
    prNumber: 52,
    prUrl: "",
    branch: "drover/issue-48",
    rss: "640M",
    cpu: "48% cpu",
    role: "impl",
    exit: null,
    state: "working",
    live: true,
  });

  // Account already prefixed with provider + fallback PR from queue entry + exited state.
  const partial = pure.laneTelemetry({
    name: "l2",
    state: "exited",
    account: "claude/guyjrt",
    exit: 1,
  }, { pr_number: 19, pr_url: "http://127.0.0.1:7781/api/v1/repos/a/pulls/19" }, NOW48);
  assert.equal(partial.providerAccount, "claude/guyjrt");
  assert.equal(partial.prNumber, 19);
  assert.equal(partial.live, false);
  assert.equal(partial.exit, 1);
  assert.equal(partial.model, "");
  assert.equal(partial.tokS, "");
});

test("#48: [lanes] rows show compact telemetry badges and PR link without raw cwd clutter, escaping XSS", () => {
  const { t, host } = sheetSandbox({
    status: {
      repos: [{ name: "drover-ui", provider: "anvil", slug: "drover-ui", web_url: "http://127.0.0.1:7781/api/v1/repos/drover-ui" }],
      open_asks: [],
    },
    queue: [{ repo: "drover-ui", issue: 48, stage: "impl", pr_number: 52 }],
    lanes: [
      {
        name: "drover-ui-48",
        repo: "drover-ui",
        issue: 48,
        role: "impl",
        state: "working",
        cwd: "/Users/secret/very/long/worktree/path/should/not/render",
        provider: "claude",
        account: "guyjrt",
        model: "claude-sonnet-4-6",
        effort: "medium",
        tok_s: 28,
        since: Math.floor(Date.now() / 1000) - 300,
      },
      {
        name: "legacy-lane",
        repo: "drover-ui",
        issue: 49,
        role: "review",
        state: "exited",
        exit: 0,
        cwd: "/tmp/old/path",
        account: "<img onerror=alert(1)>",
        model: "<script>bad()</script>",
      },
    ],
  });
  t.renderLanes();
  const html = host.innerHTML;
  assert.ok(!html.includes("/Users/secret/very/long/worktree"), "raw cwd path must not clutter lane rows");
  assert.ok(!html.includes("/tmp/old/path"), "raw cwd omitted on legacy lanes too");
  assert.match(html, /data-lane-acct>claude\/guyjrt</);
  assert.match(html, /data-lane-model[^>]*>claude-sonnet-4-6</);
  assert.match(html, /data-lane-effort>medium</);
  assert.match(html, /data-lane-toks>28 tok\/s</);
  assert.match(html, /data-lane-age>5m</);
  assert.match(html, /href="https:\/\/localhost:3443\/drover-ui\/pulls\/52"[^>]*data-pr-link>PR #52<\/a>/);
  assert.match(html, /data-lane-exit>exit 0</);
  assert.ok(!html.includes("<img onerror") && !html.includes("<script>bad"), "untrusted telemetry fields escaped");
});

test("#48: lane detail drawer shows telemetry, stop, and confirmed kill controls above laneLogHtml", async () => {
  const s = sheetSandbox({
    status: { repos: [{ name: "a", provider: "anvil", slug: "a" }], open_asks: [] },
    queue: [{ repo: "a", issue: 48, stage: "impl", pr_number: 7 }],
    lanes: [{
      name: "lane-a-48",
      repo: "a",
      issue: 48,
      role: "impl",
      state: "working",
      provider: "codex",
      account: "work",
      model: "o3",
      effort: "high",
      tok_s: 55,
      since: Math.floor(Date.now() / 1000) - 120,
      cpu_pct: 22,
      rss_bytes: 256 * 1024 * 1024,
      branch: "drover/issue-48",
    }],
  });

  const apiCalls = [];
  const toasts = [];
  let closed = 0;
  let refreshed = 0;
  const makeEl = (id, init = {}) => {
    const handlers = {};
    return {
      id,
      hidden: Boolean(init.hidden),
      disabled: false,
      isConnected: true,
      innerHTML: "",
      attrs: {},
      setAttribute(k, v) { this.attrs[k] = String(v); },
      removeAttribute(k) { delete this.attrs[k]; },
      addEventListener(ev, fn) { handlers[ev] = fn; },
      click() { return handlers.click?.({ preventDefault() {}, stopPropagation() {} }); },
    };
  };
  let els = {};
  let openedHtml = "";
  Object.assign(s.ctx, {
    api: async (url, opts) => {
      apiCalls.push([url, opts?.method || "GET", opts?.body ? JSON.parse(opts.body) : null]);
      if (url.includes("/tail")) return { tail: "[tool] npm test (completed)\nall green" };
      return { ok: true };
    },
    showToast: (m, c) => toasts.push([m, c]),
    closeSheet: () => { closed++; },
    refresh: () => { refreshed++; },
    laneLogHtml: laneLog(),
    openIssueSheet: () => {},
    openSheet: (_title, html, bind) => {
      openedHtml = html;
      els = {
        "[data-lane-log]": makeEl("log"),
        "#lane-stop": makeEl("lane-stop"),
        "#lane-kill": makeEl("lane-kill"),
        "#lane-kill-confirm": makeEl("lane-kill-confirm", { hidden: true }),
        "#lane-kill-yes": makeEl("lane-kill-yes"),
        "#lane-kill-no": makeEl("lane-kill-no"),
        "#lane-issue": makeEl("lane-issue"),
        "#lane-refresh": makeEl("lane-refresh"),
      };
      bind?.({ querySelector: (sel) => els[sel] || null });
    },
  });
  vm.runInContext(
    slice(appSrc, "async function laneAction(", "function openSettingsSheet("),
    s.ctx,
  );

  await s.ctx.openLaneTail("lane-a-48");
  await new Promise((r) => setImmediate(r));
  assert.match(openedHtml, /data-lane-hdr="lane-a-48"/);
  assert.match(openedHtml, /data-lane-acct>codex\/work</);
  assert.match(openedHtml, /data-lane-model[^>]*>o3</);
  assert.match(openedHtml, /data-lane-cpu>22% cpu</);
  assert.match(openedHtml, /data-lane-rss>256M</);
  assert.match(openedHtml, /data-lane-branch[^>]*>drover\/issue-48</);
  assert.match(openedHtml, /id="lane-stop"[^>]*data-lane-act="stop"/);
  assert.match(openedHtml, /id="lane-kill"[^>]*data-lane-act="kill"/);
  assert.match(openedHtml, /id="lane-kill-confirm"[^>]*hidden/);
  assert.match(els["[data-lane-log]"].innerHTML, /lt-tool[\s\S]*npm test[\s\S]*all green/);

  // [kill] opens inline confirmation; [cancel] hides it without posting.
  els["#lane-kill"].click();
  assert.equal(els["#lane-kill-confirm"].hidden, false);
  els["#lane-kill-no"].click();
  assert.equal(els["#lane-kill-confirm"].hidden, true);
  assert.equal(apiCalls.filter((c) => c[1] === "POST").length, 0);

  // [confirm kill] posts /kill and closes the sheet.
  els["#lane-kill"].click();
  await els["#lane-kill-yes"].click();
  assert.deepEqual(apiCalls[1], ["/api/v1/lanes/lane-a-48/kill", "POST", { actor: "ui" }]);
  assert.equal(closed, 1);
  assert.equal(refreshed, 1);

  // [stop] posts /stop and closes.
  await els["#lane-stop"].click();
  assert.deepEqual(apiCalls[2], ["/api/v1/lanes/lane-a-48/stop", "POST", { actor: "ui" }]);
  assert.equal(closed, 2);

  // Exited lanes hide stop/kill controls and display exit code.
  const deadHdr = s.g.laneSheetHeaderHtml({ name: "done-lane", state: "exited", exit: 2 }, null, NOW48);
  assert.ok(!deadHdr.includes("lane-stop") && !deadHdr.includes("lane-kill"), "exited lane omits stop/kill");
  assert.match(deadHdr, /data-lane-exit>exit 2</);
});

test("#48: recentDoneItems and Queue done · 24h/72h/7d collapsible section merge, filter and render", () => {
  const items = pure.recentDoneItems({
    recentDone: [
      { repo: "a", issue: 10, title: "recent fix", pr_number: 21, merge_sha: "abcdef1234567", merged_at: NOW48 - 3600 },
      { repo: "a", issue: 9, title: "two days ago", pr_number: 20, merge_sha: "1122334455", merged_at: NOW48 - 48 * 3600 },
    ],
    status: {
      recent_done: [
        { repo: "b", issue: 5, title: "other repo", pr_number: 8, merge_sha: "99887766", merged_at: NOW48 - 7200 },
      ],
    },
    events: [
      { kind: "merged", repo: "a", issue: 10, ts: NOW48 - 3600, data: { title: "dup", pr: 21 } },
      { kind: "merged", repo: "a", issue: 8, ts: NOW48 - 5 * 86400, data: { title: "five days", pr_number: 18, merge_sha: "deadbeef00" } },
      { kind: "merged", repo: "a", issue: 7, ts: NOW48 - 9 * 86400, data: { title: "too old" } },
    ],
    hours: 24,
    nowSec: NOW48,
  });
  assert.deepEqual(items.map((x) => `${x.repo}#${x.issue}`), ["a#10", "b#5"], "24h window dedupes and sorts newest first");

  const items72 = pure.recentDoneItems({
    recentDone: [
      { repo: "a", issue: 10, title: "recent", merged_at: NOW48 - 3600 },
      { repo: "a", issue: 9, title: "48h", merged_at: NOW48 - 48 * 3600 },
    ],
    hours: 72,
    nowSec: NOW48,
  });
  assert.deepEqual(items72.map((x) => x.issue), [10, 9]);

  const items7dRepoA = pure.recentDoneItems({
    recentDone: [{ repo: "b", issue: 1, title: "b", merged_at: NOW48 - 100 }],
    events: [{ kind: "merged", repo: "a", issue: 8, ts: NOW48 - 5 * 86400, data: { title: "five days", merge_sha: "deadbeef00" } }],
    repoFilter: "a",
    search: "deadbee",
    hours: 168,
    nowSec: NOW48,
  });
  assert.deepEqual(items7dRepoA.map((x) => x.issue), [8]);

  // Collapsed vs expanded rendering in Queue tab
  const { t, g, host } = sheetSandbox({
    status: { repos: [{ name: "a", provider: "anvil", slug: "a" }], open_asks: [] },
    queueFilter: "queued",
    queue: [],
    doneHours: 24,
    doneExpanded: false,
    recentDone: [
      { repo: "a", issue: 10, title: "Ship <parity>", pr_number: 21, merge_sha: "abcdef1234567", merged_at: Math.floor(Date.now() / 1000) - 1800 },
    ],
  });
  t.renderQueue();
  assert.match(host.innerHTML, /id="btn-backlog"[^>]*data-open-backlog><span>backlog<\/span>/);
  assert.match(host.innerHTML, /<details class="done-sec" data-done-sec><summary[^>]*>[\s\S]*done · 24h \(1\)/);
  assert.ok(!host.innerHTML.includes("data-done-windows"), "collapsed done section omits expanded pills");

  const exp = g.doneSectionHtml(
    [{ repo: "a", issue: 10, title: "Ship <parity>", pr_number: 21, merge_sha: "abcdef1234567", merged_at: NOW48 - 1800 }],
    { hours: 168, expanded: true, nowSec: NOW48 },
  );
  assert.match(exp, /<details class="done-sec" data-done-sec open>/);
  assert.match(exp, /done · 7d \(1\)/);
  assert.match(exp, /data-done-win="24"[\s\S]*24h[\s\S]*data-done-win="72"[\s\S]*72h[\s\S]*class="on" data-done-win="168"><span>7d<\/span>/);
  assert.match(exp, /<b>a#10<\/b> Ship &lt;parity&gt;/);
  assert.match(exp, /data-pr-link>PR #21</);
  assert.match(exp, /data-done-sha title="abcdef1234567">abcdef1</);
  assert.match(exp, /data-done-age>30m</);
});

test("#48: filterBacklogIssues and openBacklogSheet fetch repo issues and 1-tap [+ queue]", async () => {
  const raw = [
    { number: 1, title: "Already queued", state: "open", labels: ["ui"] },
    { number: 2, title: "Closed item", state: "closed", labels: [] },
    { number: 3, title: "Dark mode", state: "open", labels: ["theme", "ux"] },
    { number: 4, title: "Backlog API", state: "open", labels: ["api"] },
  ];
  const q = [{ repo: "drover-ui", issue: 1, stage: "queued" }, { repo: "drover-ui", issue: 99, stage: "merged" }];
  assert.deepEqual(pure.filterBacklogIssues(raw, q, "drover-ui").map((x) => x.number), [3, 4]);
  assert.deepEqual(pure.filterBacklogIssues(raw, q, "drover-ui", "theme").map((x) => x.number), [3]);
  assert.deepEqual(pure.filterBacklogIssues(raw, q, "drover-ui", "#4").map((x) => x.number), [4]);

  const s = sheetSandbox({
    status: { repos: [{ name: "drover-ui", paused: false }, { name: "drover", paused: false }], open_asks: [] },
    queue: q,
  });
  const apiCalls = [];
  const toasts = [];
  let refreshed = 0;
  let queuedBtns = [];
  const host = {
    isConnected: true,
    _html: "",
    get innerHTML() { return this._html; },
    set innerHTML(v) {
      this._html = v;
      queuedBtns = [...v.matchAll(/data-backlog-queue="(\d+)"/g)].map((m) => {
        const h = {};
        return {
          dataset: { backlogQueue: m[1] },
          disabled: false,
          setAttribute() {},
          removeAttribute() {},
          addEventListener(ev, fn) { h[ev] = fn; },
          click() { return h.click?.({ stopPropagation() {} }); },
        };
      });
    },
    querySelectorAll(sel) {
      if (sel === "[data-backlog-queue]") return queuedBtns;
      return [];
    },
  };
  const selHandlers = {};
  const inpHandlers = {};
  const selEl = { value: "drover-ui", addEventListener: (e, f) => { selHandlers[e] = f; } };
  const inpEl = { value: "", addEventListener: (e, f) => { inpHandlers[e] = f; } };
  const titleEl = { textContent: "" };
  Object.assign(s.ctx, {
    $: (id) => (id === "#sheet-title" ? titleEl : null),
    Element: Object,
    api: async (url, opts) => {
      apiCalls.push([url, opts?.method || "GET", opts?.body ? JSON.parse(opts.body) : null]);
      if (url === "/api/v1/repos/drover-ui/issues") return raw;
      if (url === "/api/v1/repos/drover/issues") return [{ number: 10, title: "Core task", state: "open" }];
      return { ok: true };
    },
    showToast: (m, c) => toasts.push([m, c]),
    refresh: () => { refreshed++; },
    openIssueSheet: () => {},
    openSheet: (_t, _h, bind) => {
      bind?.({
        querySelector: (qSel) =>
          qSel === "[data-backlog-host]" ? host : qSel === "#bl-repo" ? selEl : qSel === "#bl-search" ? inpEl : null,
      });
    },
  });
  vm.runInContext(slice(appSrc, "async function openBacklogSheet(", "async function laneAction("), s.ctx);

  await s.ctx.openBacklogSheet("drover-ui");
  await new Promise((r) => setImmediate(r));
  assert.equal(apiCalls[0][0], "/api/v1/repos/drover-ui/issues");
  assert.match(host.innerHTML, /<b>#3<\/b> Dark mode[\s\S]*<b>#4<\/b> Backlog API/);
  assert.ok(!host.innerHTML.includes("Already queued") && !host.innerHTML.includes("Closed item"));

  // 1-tap [+ queue] posts POST /api/v1/queue and removes #3 from backlog list
  await queuedBtns[0].click();
  assert.deepEqual(apiCalls[1], ["/api/v1/queue", "POST", { repo: "drover-ui", issue: 3, actor: "ui" }]);
  assert.ok(!host.innerHTML.includes("Dark mode"), "queued issue removed immediately from backlog list");
  assert.match(host.innerHTML, /Backlog API/);
  assert.equal(refreshed, 1);

  // Switching repo fetches the selected repo's issues
  selEl.value = "drover";
  selHandlers.change();
  await new Promise((r) => setImmediate(r));
  assert.equal(apiCalls[2][0], "/api/v1/repos/drover/issues");
  assert.equal(titleEl.textContent, "backlog · drover");
  assert.match(host.innerHTML, /<b>#10<\/b> Core task/);
});

test("#48: issueVerdicts and issue detail sheet show last verdict, history, conflict banner, and merged meta", () => {
  const q = {
    repo: "a",
    issue: 2,
    stage: "fix",
    round: 2,
    head_sha: "abc1234567",
    pr_number: 7,
    last_verdict: "FAIL: unit tests failed on <edge>",
    workflow: { update_conflict: { files: ["web/src/app.js"] } },
  };
  const evs = [
    { seq: 10, kind: "verdict", repo: "a", issue: 2, ts: NOW48 - 600, data: { body: "FAIL: lint error", head_sha: "0001111", pr: 7 } },
    { seq: 12, kind: "verdict", repo: "a", issue: 2, ts: NOW48 - 120, data: { body: "FAIL: unit tests failed on <edge>", head_sha: "abc1234567", pr: 7 } },
    { seq: 13, kind: "verdict", repo: "a", issue: 99, ts: NOW48 - 60, data: { body: "PASS: other issue" } },
  ];
  const vs = pure.issueVerdicts(q, evs);
  assert.equal(vs.length, 2, "dedupes last_verdict against newest verdict event");
  assert.equal(vs[0].fail, true);
  assert.equal(vs[0].body, "FAIL: unit tests failed on <edge>");
  assert.equal(vs[1].body, "FAIL: lint error");

  const sb = issueSheetSandbox({
    status: { repos: [{ name: "a", max_rounds: 3 }], open_asks: [] },
    queue: [q],
    events: evs,
  });
  const { html } = sb.open({ repo: "a", number: 2, title: "Fix issue", body: "Detailed description" });
  assert.match(html, /data-update-conflict><b>update conflict<\/b>: web\/src\/app\.js</);
  assert.match(html, /data-verdicts>[\s\S]*verdict · FAIL \(2\)/);
  assert.match(html, /data-last-verdict>FAIL: unit tests failed on &lt;edge&gt;</);
  assert.match(html, /data-verdict-history><summary>previous verdicts \(1\)<\/summary>[\s\S]*FAIL: lint error/);
  assert.match(html, /Detailed description/);

  // Merged issue detail sheet displays merge SHA and hides [enqueue]
  const doneOpen = sb.open({ repo: "a", number: 55, title: "Done PR", state: "closed", merge_sha: "fedcba9876", merged_at: NOW48 - 3600 });
  assert.match(doneOpen.html, /data-merge-sha title="fedcba9876">merged fedcba9</);
  assert.ok(!doneOpen.html.includes('id="iss-enqueue"'), "closed/merged issues do not show enqueue button");
});

test("#48: recentDoneItems excludes undated merged items unless another source supplies a timestamp", () => {
  const res24 = pure.recentDoneItems({
    recentDone: [
      { repo: "a", issue: 1, title: "undated recent_done" },
      { repo: "a", issue: 2, title: "dated recent", merged_at: NOW48 - 1800 },
    ],
    queue: [
      { repo: "a", issue: 3, stage: "merged", title: "undated queue merged" },
      { repo: "a", issue: 4, stage: "merged", title: "queue merged backed by event" },
    ],
    events: [
      { kind: "merged", repo: "a", issue: 4, ts: NOW48 - 3600, data: { merge_sha: "1234567" } },
      { kind: "merged", repo: "a", issue: 5, data: { title: "undated event" } },
    ],
    hours: 24,
    nowSec: NOW48,
  });
  assert.deepEqual(res24.map((x) => x.issue), [2, 4], "undated items never inflate 24h count; dated event enriches undated queue item");

  const res7d = pure.recentDoneItems({
    recentDone: [{ repo: "a", issue: 1, title: "still undated" }],
    hours: 168,
    nowSec: NOW48,
  });
  assert.deepEqual(res7d, [], "undated items are excluded from 7d window too");
});

test("#48: 72h and 7d done windows survive periodic refresh polls and ignore stale out-of-order responses", async () => {
  const nowSec = Math.floor(Date.now() / 1000);
  const oldMerged = { seq: 10, kind: "merged", repo: "a", issue: 41, ts: nowSec - 50 * 3600, data: { title: "fifty hours ago", pr: 90, merge_sha: "aaaa1111" } };
  const weekMerged = { seq: 5, kind: "merged", repo: "a", issue: 40, ts: nowSec - 5 * 86400, data: { title: "five days ago", pr: 88, merge_sha: "bbbb2222" } };
  const freshEv = { seq: 200, kind: "lane-ended", repo: "a", issue: 99, ts: nowSec - 60, data: {} };

  const s = sheetSandbox({
    tab: "queue",
    queueFilter: "queued",
    status: { repos: [{ name: "a", provider: "anvil", slug: "a" }], open_asks: [] },
    doneHours: 24,
    doneExpanded: true,
    events: [],
    log: { key: "", events: [] },
    doneEvents: [],
    recentDone: [],
  });
  let failMergedFetch = false;
  let releaseStaleQueue = null;
  const fetched = [];
  const ldEl = { hidden: true };
  const orig$ = s.ctx.$;
  Object.assign(s.ctx, {
    $: (sel) => (sel === "#ld" ? ldEl : orig$(sel)),
    builds: { seen() {} },
    renderAll: () => s.t.renderQueue(),
    renderQueue: () => s.t.renderQueue(),
    trackMoments() {},
    refreshEpicClosed: async () => false,
    showToast() {},
    syncHeader() {},
    api: async (url) => {
      fetched.push(url);
      if (url === "/api/v1/status") return { repos: [{ name: "a", provider: "anvil", slug: "a" }], open_asks: [] };
      if (url === "/api/v1/stats") return {};
      if (url === "/api/v1/issues?open=true") return [];
      if (url === "/api/v1/lanes") return [];
      if (url.startsWith("/api/v1/events?kind=merged")) {
        if (failMergedFetch) throw new Error("timeout");
        return [oldMerged, weekMerged];
      }
      if (url.startsWith("/api/v1/events?limit=")) return [freshEv];
      if (url === "/api/v1/queue?done_hours=24") {
        if (releaseStaleQueue) {
          await new Promise((r) => { releaseStaleQueue = r; });
        }
        return { items: [], recent_done: [] };
      }
      if (url.startsWith("/api/v1/queue?done_hours=")) return []; // older server returning plain array
      return [];
    },
  });
  vm.runInContext(
    slice(appSrc, "let loading = false;", "// Closed epic members feed"),
    s.ctx,
  );

  // Switch to 72h, load extended merged events, then run a poll refresh().
  s.ctx.state.doneHours = 72;
  await s.ctx.refreshDone(72);
  assert.match(s.host.innerHTML, /done · 72h \(1\)/);
  assert.match(s.host.innerHTML, /<b>a#41<\/b> fifty hours ago/);

  await s.ctx.refresh(true);
  assert.ok(fetched.includes("/api/v1/queue?done_hours=72"), "poll sends current done_hours=72");
  assert.ok(fetched.includes("/api/v1/events?kind=merged&limit=250"), "poll refreshes extended merged events for >24h");
  assert.equal(s.ctx.state.events.length, 1, "live state.events stays unpolluted by 72h/7d merged history");
  assert.match(s.host.innerHTML, /done · 72h \(1\)/);
  assert.match(s.host.innerHTML, /<b>a#41<\/b> fifty hours ago/, "72h merged item survives poll");

  // Switch to 7d and survive a poll even if the optional kind=merged fetch fails transiently.
  s.ctx.state.doneHours = 168;
  await s.ctx.refreshDone(168);
  assert.match(s.host.innerHTML, /done · 7d \(2\)/);
  assert.match(s.host.innerHTML, /<b>a#40<\/b> five days ago/);
  failMergedFetch = true;
  await s.ctx.refresh(true);
  assert.match(s.host.innerHTML, /done · 7d \(2\)/, "transient merged-events fetch failure keeps previous 7d doneEvents");
  assert.match(s.host.innerHTML, /<b>a#40<\/b> five days ago/);
  failMergedFetch = false;

  // Switching 24h -> 7d while a 24h refresh() is still in flight must not clobber the 7d data.
  s.ctx.state.doneHours = 24;
  releaseStaleQueue = true;
  const inFlightRefresh = s.ctx.refresh(true);
  await new Promise((r) => setImmediate(r));
  s.ctx.state.doneHours = 168;
  await s.ctx.refreshDone(168);
  assert.equal(s.ctx.state.doneEvents.length, 2);
  const unblock = releaseStaleQueue;
  releaseStaleQueue = null;
  unblock();
  await inFlightRefresh;
  assert.equal(s.ctx.state.doneEvents.length, 2, "stale 24h refresh cannot wipe 7d doneEvents");
  assert.match(s.host.innerHTML, /done · 7d \(2\)/);
});

test("#48: failed, error, crashed, unknown, and exited lanes are non-live and hide stop/kill controls", () => {
  const { g, ctx } = sheetSandbox();
  for (const st of ["failed", "error", "crashed", "dead", "exited", "done", "stopped", "killed", "", "mystery"]) {
    const t = pure.laneTelemetry({ name: "l", state: st }, null, NOW48);
    assert.equal(t.live, false, `state "${st}" must not count as live`);
    const hdr = g.laneSheetHeaderHtml({ name: "l", state: st }, null, NOW48);
    assert.ok(!hdr.includes("lane-stop") && !hdr.includes("lane-kill"), `state "${st}" must omit stop/kill buttons`);
  }
  for (const st of ["failed", "error", "crashed", "dead"]) {
    assert.equal(ctx.laneStateTone(st), "bad", `laneStateTone treats "${st}" as bad, matching live=false`);
  }
  // Contradictory exited lane with numeric exit code is also non-live.
  assert.equal(pure.laneTelemetry({ name: "l", state: "working", exit: 1 }, null, NOW48).live, false);
  // Active and waiting states remain live.
  for (const st of ["starting", "running", "working", "idle", "asleep", "blocked", "needs", "waiting-ask", "waiting-approval", "rate-limited"]) {
    assert.equal(pure.laneTelemetry({ name: "l", state: st }, null, NOW48).live, true, `state "${st}" should be live`);
  }
});

test("#48: openIssueSheet hides queue mutation actions when a merged item still has a merged queue entry, and queuedOnlyItems omits merged", () => {
  const mergedQ = {
    repo: "a",
    issue: 55,
    stage: "merged",
    position: 1,
    pr_number: 70,
    head_sha: "fedcba9876",
    updated_at: Math.floor(Date.now() / 1000) - 600,
    blocked_by: [],
  };
  const openQ = { repo: "a", issue: 56, stage: "queued", position: 2 };
  const sb = issueSheetSandbox({
    status: { repos: [{ name: "a", max_rounds: 3 }], open_asks: [] },
    queue: [mergedQ, openQ],
    events: [],
  });
  const { html } = sb.open({
    repo: "a",
    number: 55,
    title: "Done PR still in queue",
    state: "closed",
    stage: "merged",
    merge_sha: "fedcba9876",
    merged_at: NOW48 - 600,
  });
  for (const id of ["iss-top", "iss-park", "iss-block", "iss-unqueue", "iss-blk", "iss-enqueue"]) {
    assert.ok(!html.includes(`id="${id}"`), `merged issue sheet must not offer ${id}`);
  }
  assert.match(html, /id="iss-filter-repo"/, "filter button stays available");

  // Queue tab: merged entry appears in done section only, never duplicated in queued section or queueRanks.
  const b = sheetSandbox({
    status: { repos: [{ name: "a", provider: "anvil", slug: "a" }], open_asks: [] },
    queueFilter: "queued",
    queue: [mergedQ, openQ],
    doneHours: 24,
    doneExpanded: true,
  });
  assert.deepEqual([...b.t.queueRanks([mergedQ, openQ]).entries()], [["a#56", 1]], "queueRanks skips merged entries");
  b.t.renderQueue();
  const [queuedPart, donePart] = b.host.innerHTML.split("data-done-sec");
  assert.ok(queuedPart.includes("a#56") && !queuedPart.includes("a#55"), "merged issue does not render in queued section");
  assert.ok(donePart.includes("a#55"), "merged issue renders in done section");
});

test("#48: issueVerdicts dedupes last_verdict against older events and keeps undated fallback last even after updated_at bumps", () => {
  const evs = [
    { seq: 10, kind: "verdict", repo: "a", issue: 2, ts: NOW48 - 600, data: { body: "FAIL: older lint failure", head_sha: "1111111", pr: 7 } },
    { seq: 15, kind: "verdict", repo: "a", issue: 2, ts: NOW48 - 60, data: { body: "PASS: all fixed", head_sha: "2222222", pr: 7 } },
  ];
  // Case 1: stale q.last_verdict matches an OLDER event (not list[0]) -> must not duplicate or become latest.
  const dupOld = pure.issueVerdicts(
    { repo: "a", issue: 2, last_verdict: "FAIL: older lint failure", updated_at: NOW48 - 5, head_sha: "1111111", pr_number: 7 },
    evs,
  );
  assert.deepEqual(dupOld.map((v) => v.body), ["PASS: all fixed", "FAIL: older lint failure"]);

  // Case 2: a stage change bumps q.updated_at newer than all verdict events while q.last_verdict is a stale/unmatched FAIL ->
  // fallback carries no timestamp (ts: null) so it sorts LAST and never shows as the latest verdict.
  const bumpedStage = pure.issueVerdicts(
    { repo: "a", issue: 2, stage: "ready-to-merge", last_verdict: "FAIL: stale summary", updated_at: NOW48 - 5, head_sha: "2222222", pr_number: 7 },
    evs,
  );
  assert.deepEqual(bumpedStage.map((v) => v.body), ["PASS: all fixed", "FAIL: older lint failure", "FAIL: stale summary"]);
  assert.equal(bumpedStage[0].pass, true, "latest verdict stays the real PASS event");
  assert.equal(bumpedStage[2].ts, null, "last_verdict fallback has no date");

  // Case 3: no verdict events exist at all -> last_verdict fallback renders alone with ts: null.
  const onlyFallback = pure.issueVerdicts(
    { repo: "a", issue: 2, last_verdict: "FAIL: no events in window", updated_at: NOW48 - 5, head_sha: "3333333", pr_number: 7 },
    [],
  );
  assert.deepEqual(onlyFallback.map((v) => v.body), ["FAIL: no events in window"]);
  assert.equal(onlyFallback[0].ts, null);
});

test("#48: merged and closed queue entries are excluded from queued chip, search placeholder, repoOrder, toTopOrder, and isFirstInRepo", async () => {
  const queue = [
    { repo: "a", issue: 1, stage: "merged", position: 1, updated_at: NOW48 - 300 },
    { repo: "a", issue: 2, stage: "closed", position: 2, updated_at: NOW48 - 200 },
    { repo: "a", issue: 10, stage: "queued", position: 10 },
    { repo: "a", issue: 20, stage: "impl", position: 20 },
  ];
  assert.equal(pure.isActiveQueueItem(queue[0]), false);
  assert.equal(pure.isActiveQueueItem(queue[1]), false);
  assert.equal(pure.isActiveQueueItem(queue[2]), true);
  assert.deepEqual(pure.activeQueueItems(queue).map((q) => q.issue), [10, 20]);
  assert.deepEqual(pure.repoOrder(queue, "a"), [10, 20], "repoOrder omits merged and closed entries");
  assert.deepEqual(pure.toTopOrder(queue, "a", 20), [20, 10], "toTopOrder reorder payload omits merged and closed entries");

  // Queue tab: chip says "queued 2" (not 4) and placeholder says "filter 2 queued issues"
  const b = sheetSandbox({
    status: { repos: [{ name: "a", provider: "anvil", slug: "a", configured_cap: 2, in_flight: 1 }], open_asks: [] },
    queueFilter: "queued",
    queue,
    doneHours: 24,
    doneExpanded: false,
  });
  b.t.renderQueue();
  assert.match(b.host.innerHTML, /data-qf="queued"><span>queued 2<\/span>/, "queued chip counts only active queue entries");
  assert.match(b.host.innerHTML, /placeholder="filter 2 queued issues/, "search placeholder counts only active queue entries");
  assert.match(b.host.innerHTML, /data-active-repo="a"><span>● a 1\/2 · 2<\/span>/, "repo pill counts only active queue entries");

  // Issue sheet: #10 is first active issue even though merged #1 has position 1 -> must NOT show "move to top"
  const sb = issueSheetSandbox({
    status: { repos: [{ name: "a", max_rounds: 3 }], open_asks: [] },
    queue,
    events: [],
  });
  const firstActive = sb.open({ repo: "a", number: 10, title: "First active" });
  assert.ok(!firstActive.html.includes('id="iss-top"'), "first active issue hides move-to-top despite lower-position merged entry");

  // Second active issue #20 shows move-to-top and reorder sends [20, 10] (never #1 or #2)
  const secondActive = sb.open({ repo: "a", number: 20, title: "Second active" });
  assert.ok(secondActive.html.includes('id="iss-top"'), "second active issue shows move-to-top");
  const reorderPosts = [];
  const actCtx = sheetSandbox({ queue });
  Object.assign(actCtx.ctx, {
    api: async (url, opts) => { reorderPosts.push([url, JSON.parse(opts.body)]); return {}; },
    showToast() {},
    refresh() {},
  });
  vm.runInContext(slice(appSrc, "async function queueAction(", "function classifyEvent("), actCtx.ctx);
  await actCtx.ctx.queueAction("top", "a", 20);
  assert.deepEqual(reorderPosts, [["/api/v1/queue/a/reorder", { order: [20, 10], actor: "ui" }]]);
});

test("#48: backlog drawer + queue captures targetRepo before async request so repo switch mid-request does not corrupt toast or new repo list", async () => {
  const s = sheetSandbox({
    status: { repos: [{ name: "drover-ui", paused: false }, { name: "drover", paused: false }], open_asks: [] },
    queue: [],
  });
  const toasts = [];
  const apiCalls = [];
  let releaseQueuePost = null;
  let queuedBtns = [];
  const host = {
    isConnected: true,
    _html: "",
    get innerHTML() { return this._html; },
    set innerHTML(v) {
      this._html = v;
      queuedBtns = [...v.matchAll(/data-backlog-queue="(\d+)"/g)].map((m) => {
        const h = {};
        return {
          isConnected: true,
          dataset: { backlogQueue: m[1] },
          disabled: false,
          setAttribute() {},
          removeAttribute() {},
          addEventListener(ev, fn) { h[ev] = fn; },
          click() { return h.click?.({ stopPropagation() {} }); },
        };
      });
    },
    querySelectorAll(sel) {
      if (sel === "[data-backlog-queue]") return queuedBtns;
      return [];
    },
  };
  const selHandlers = {};
  const selEl = { value: "drover-ui", addEventListener: (e, f) => { selHandlers[e] = f; } };
  const inpEl = { value: "", addEventListener() {} };
  const titleEl = { textContent: "" };
  Object.assign(s.ctx, {
    $: (id) => (id === "#sheet-title" ? titleEl : null),
    Element: Object,
    api: async (url, opts) => {
      apiCalls.push([url, opts?.method || "GET", opts?.body ? JSON.parse(opts.body) : null]);
      if (url === "/api/v1/repos/drover-ui/issues") return [{ number: 12, title: "UI twelve", state: "open" }];
      if (url === "/api/v1/repos/drover/issues") return [{ number: 12, title: "Drover twelve", state: "open" }];
      if (url === "/api/v1/queue") {
        await new Promise((r) => { releaseQueuePost = r; });
        return { ok: true };
      }
      return {};
    },
    showToast: (m, c) => toasts.push([m, c]),
    refresh: () => {},
    openIssueSheet: () => {},
    openSheet: (_t, _h, bind) => {
      bind?.({
        querySelector: (qSel) =>
          qSel === "[data-backlog-host]" ? host : qSel === "#bl-repo" ? selEl : qSel === "#bl-search" ? inpEl : null,
      });
    },
  });
  vm.runInContext(slice(appSrc, "async function openBacklogSheet(", "async function laneAction("), s.ctx);

  await s.ctx.openBacklogSheet("drover-ui");
  await new Promise((r) => setImmediate(r));
  assert.match(host.innerHTML, /<b>#12<\/b> UI twelve/);

  // Start queuing drover-ui#12, then immediately switch dropdown to drover before POST finishes.
  const queueClick = queuedBtns[0].click();
  await new Promise((r) => setImmediate(r));
  selEl.value = "drover";
  selHandlers.change();
  await new Promise((r) => setImmediate(r));
  assert.match(host.innerHTML, /<b>#12<\/b> Drover twelve/, "switched to drover backlog showing drover#12");

  // Finish the in-flight POST for drover-ui#12.
  releaseQueuePost();
  await queueClick;
  assert.deepEqual(toasts, [["queued drover-ui#12", "g"]], "toast names original repo drover-ui#12, not switched repo drover");
  assert.match(host.innerHTML, /<b>#12<\/b> Drover twelve/, "drover#12 stays visible in drover backlog list");

  // Switching back to drover-ui before refresh() still remembers drover-ui#12 was queued.
  selEl.value = "drover-ui";
  selHandlers.change();
  await new Promise((r) => setImmediate(r));
  assert.ok(!host.innerHTML.includes("UI twelve"), "drover-ui#12 stays removed when switching back to drover-ui");
});

test("#48: refreshDone surfaces fetch failures via toast instead of silently swallowing them", async () => {
  const s = sheetSandbox({
    tab: "queue",
    queueFilter: "queued",
    status: { repos: [{ name: "a", provider: "anvil", slug: "a" }], open_asks: [] },
    doneHours: 168,
    doneExpanded: true,
    events: [],
    log: { key: "", events: [] },
    doneEvents: [],
    recentDone: [],
  });
  const toasts = [];
  Object.assign(s.ctx, {
    renderQueue: () => s.t.renderQueue(),
    showToast: (m, c) => toasts.push([m, c]),
    api: async () => { throw new Error("network down"); },
  });
  vm.runInContext(
    slice(appSrc, "let loading = false;", "// Closed epic members feed"),
    s.ctx,
  );
  await s.ctx.refreshDone(168);
  assert.deepEqual(toasts, [["done 7d fetch failed: network down", "r"]]);
});

test("#48: switching repo in backlog while old list is loaded never renders old issues under new repo during load or error", async () => {
  const s = sheetSandbox({
    status: { repos: [{ name: "alpha", paused: false }, { name: "beta", paused: false }, { name: "gamma", paused: false }], open_asks: [] },
    queue: [],
  });
  let releaseBeta = null;
  let hostHtml = "";
  const host = {
    isConnected: true,
    get innerHTML() { return hostHtml; },
    set innerHTML(v) { hostHtml = v; },
    querySelectorAll() { return []; },
  };
  let onRepoChange = null;
  let onSearchInput = null;
  const selEl = { value: "alpha", addEventListener: (e, f) => { if (e === "change") onRepoChange = f; } };
  const inpEl = { value: "", addEventListener: (e, f) => { if (e === "input") onSearchInput = f; } };
  const titleEl = { textContent: "" };
  Object.assign(s.ctx, {
    $: (id) => (id === "#sheet-title" ? titleEl : null),
    Element: Object,
    api: async (url) => {
      if (url === "/api/v1/repos/alpha/issues") return [{ number: 5, title: "Alpha old item", state: "open" }];
      if (url === "/api/v1/repos/beta/issues") {
        await new Promise((r) => { releaseBeta = r; });
        return [{ number: 8, title: "Beta fresh item", state: "open" }, { number: 9, title: "Beta other", state: "open" }];
      }
      if (url === "/api/v1/repos/gamma/issues") throw new Error("gamma offline");
      return [];
    },
    showToast() {},
    refresh() {},
    openIssueSheet() {},
    openSheet: (_t, _h, bind) => {
      bind?.({
        querySelector: (sel) =>
          sel === "[data-backlog-host]" ? host : sel === "#bl-repo" ? selEl : sel === "#bl-search" ? inpEl : null,
      });
    },
  });
  vm.runInContext(slice(appSrc, "async function openBacklogSheet(", "async function laneAction("), s.ctx);

  await s.ctx.openBacklogSheet("alpha");
  await new Promise((r) => setImmediate(r));
  assert.match(hostHtml, /<b>#5<\/b> Alpha old item/);

  // Switch to beta while beta's fetch is still pending, then type into search.
  selEl.value = "beta";
  const betaLoad = onRepoChange();
  assert.match(hostHtml, /loading open issues for beta/);
  inpEl.value = "fresh";
  onSearchInput();
  assert.ok(!hostHtml.includes("Alpha old item"), "typing while new repo loads must not render old repo issues");
  assert.match(hostHtml, /loading open issues for beta/, "typing while loading keeps loading state");

  // Once beta resolves, the typed search filters beta's issues.
  releaseBeta();
  await betaLoad;
  assert.match(hostHtml, /<b>#8<\/b> Beta fresh item/);
  assert.ok(!hostHtml.includes("Beta other") && !hostHtml.includes("Alpha old item"));

  // Switch to gamma whose fetch fails, then type in search -> must keep error and never re-show beta issues.
  selEl.value = "gamma";
  await onRepoChange();
  assert.match(hostHtml, /gamma offline/);
  inpEl.value = "Beta";
  onSearchInput();
  assert.match(hostHtml, /gamma offline/, "typing after failed repo load keeps error message");
  assert.ok(!hostHtml.includes("Beta fresh item"), "failed repo load never falls back to previous repo issues");
});

test("#48: merged-but-open issue stays out of both Queue open-issues backlog and [backlog] drawer while excluded from active counts", () => {
  const queue = [
    { repo: "a", issue: 42, stage: "merged", position: 1, merged_at: NOW48 - 1200, merge_sha: "abc1234", pr_number: 99 },
    { repo: "a", issue: 43, stage: "queued", position: 2 },
  ];
  const openIssues = [
    { repo: "a", number: 42, title: "Merged to staging still open", state: "open", labels: [] },
    { repo: "a", number: 43, title: "Actively queued", state: "open", labels: [] },
    { repo: "a", number: 44, title: "Real unqueued backlog", state: "open", labels: [] },
  ];
  assert.deepEqual([...pure.queuedKeySet(queue)], ["a#42", "a#43"]);
  assert.deepEqual(
    pure.filterBacklogIssues(openIssues, queue, "a").map((x) => x.number),
    [44],
    "filterBacklogIssues excludes merged-but-open #42 and active #43",
  );

  const b = sheetSandbox({
    status: { repos: [{ name: "a", provider: "anvil", slug: "a", configured_cap: 2, in_flight: 0 }], open_asks: [] },
    queueFilter: "all",
    issues: openIssues,
    queue,
    doneHours: 24,
    doneExpanded: true,
  });
  b.t.renderQueue();
  const [beforeOpen, openSection] = b.host.innerHTML.split('<p class="sh">open issues (');
  assert.ok(openSection, "open issues backlog section rendered");
  assert.match(openSection, /^1\)/, "only #44 counts as unqueued open backlog");
  assert.ok(openSection.includes("Real unqueued backlog"), "real backlog issue is shown");
  assert.ok(!openSection.includes("Merged to staging still open"), "merged-but-open issue stays out of open issues backlog");
  assert.match(beforeOpen, /data-qf="queued"><span>queued 1<\/span>/, "queued chip still counts only active #43");
});

test("#48: closed issue that is still actively queued keeps remove-from-queue button in openIssueSheet", () => {
  assert.deepEqual(
    pure.issueSheetActions({ repo: "a", issue: 7, stage: "queued" }, { state: "closed" }),
    { canQueueAct: false, canRemove: true, canEnqueue: false },
  );
  assert.deepEqual(
    pure.issueSheetActions({ repo: "a", issue: 7, stage: "queued" }, { state: "open" }),
    { canQueueAct: true, canRemove: true, canEnqueue: false },
  );
  assert.deepEqual(
    pure.issueSheetActions({ repo: "a", issue: 7, stage: "merged" }, { state: "closed" }),
    { canQueueAct: false, canRemove: false, canEnqueue: false },
  );
  assert.deepEqual(
    pure.issueSheetActions(null, { state: "open" }),
    { canQueueAct: false, canRemove: false, canEnqueue: true },
  );
  assert.deepEqual(
    pure.issueSheetActions(null, { state: "open", stage: "merged" }),
    { canQueueAct: false, canRemove: false, canEnqueue: false },
  );

  const sb = issueSheetSandbox({
    status: { repos: [{ name: "a", max_rounds: 3 }], open_asks: [] },
    queue: [{ repo: "a", issue: 7, stage: "queued", position: 1, blocked_by: [] }],
    events: [],
  });
  const { html } = sb.open({ repo: "a", number: 7, title: "Closed upstream while queued", state: "closed" });
  assert.ok(html.includes('id="iss-unqueue"'), "closed issue still in queue keeps remove-from-queue button");
  for (const id of ["iss-top", "iss-park", "iss-block", "iss-blk", "iss-enqueue"]) {
    assert.ok(!html.includes(`id="${id}"`), `closed issue omits ${id}`);
  }
});

test("#48: pickQueueEntry, queueMapByKey, openIssueSheet, groupLanes, and renderLanes prefer active entry over stale merged entry", () => {
  const staleMerged = { repo: "a", issue: 15, stage: "merged", pr_number: 30, updated_at: NOW48 - 72 * 3600 };
  const liveActive = { repo: "a", issue: 15, stage: "review", pr_number: 95, round: 2, updated_at: NOW48 - 60, blocked_by: [] };

  // Active beats stale merged regardless of array order.
  assert.equal(pure.pickQueueEntry([staleMerged, liveActive], "a", 15).stage, "review");
  assert.equal(pure.pickQueueEntry([liveActive, staleMerged], "a", 15).stage, "review");
  assert.equal(pure.queueMapByKey([staleMerged, liveActive]).get("a#15").pr_number, 95);
  assert.equal(pure.queueMapByKey([liveActive, staleMerged]).get("a#15").pr_number, 95);

  // openIssueSheet treats the re-queued issue as live (shows park, block, remove controls, and PR #95).
  const sb = issueSheetSandbox({
    status: { repos: [{ name: "a", max_rounds: 3 }], open_asks: [] },
    queue: [staleMerged, liveActive],
    events: [],
  });
  const opened = sb.open({ repo: "a", number: 15, title: "Re-opened issue", state: "open" });
  assert.ok(opened.html.includes('id="iss-park"'), "re-queued issue shows live park control");
  assert.ok(opened.html.includes('id="iss-unqueue"'), "re-queued issue shows remove control");
  assert.match(opened.html, /PR #95/, "re-queued issue displays active PR #95 instead of stale PR #30");

  // groupLanes and renderLanes use the active entry even when stale merged entry comes last.
  const lane = { name: "drv-a-15-rev", repo: "a", issue: 15, state: "working", role: "impl", provider: "codex", model: "gpt-5.4" };
  const s = sheetSandbox({
    status: { repos: [{ name: "a", provider: "anvil", slug: "a", configured_cap: 1, in_flight: 1 }], open_asks: [] },
    lanes: [lane],
    queue: [liveActive, staleMerged],
  });
  const grouped = s.t.groupLanes([lane], [liveActive, staleMerged], []);
  assert.equal(grouped.gate.length, 1, "lane with active review stage lands in gate group");
  assert.equal(grouped.gate[0].stage, "review");
  s.t.renderLanes();
  assert.match(s.host.innerHTML, /PR #95/, "lane row links active PR #95 instead of stale PR #30");
});

test("#48: refresh and refreshDone skip extra merged-events fetch when server supplies queue.recent_done", async () => {
  const nowSec = Math.floor(Date.now() / 1000);
  const fetched = [];
  const s = sheetSandbox({
    tab: "queue",
    queueFilter: "queued",
    status: { repos: [{ name: "a", provider: "anvil", slug: "a" }], open_asks: [] },
    doneHours: 168,
    doneExpanded: true,
    events: [],
    log: { key: "", events: [] },
    doneEvents: [],
    recentDone: [],
  });
  const ldEl = { hidden: true };
  const orig$ = s.ctx.$;
  Object.assign(s.ctx, {
    $: (sel) => (sel === "#ld" ? ldEl : orig$(sel)),
    builds: { seen() {} },
    renderAll: () => s.t.renderQueue(),
    renderQueue: () => s.t.renderQueue(),
    trackMoments() {},
    refreshEpicClosed: async () => false,
    showToast() {},
    syncHeader() {},
    api: async (url) => {
      fetched.push(url);
      if (url === "/api/v1/status") return { repos: [{ name: "a", provider: "anvil", slug: "a" }], open_asks: [] };
      if (url === "/api/v1/stats") return {};
      if (url === "/api/v1/issues?open=true") return [];
      if (url === "/api/v1/lanes") return [];
      if (url.startsWith("/api/v1/events?limit=")) return [];
      if (url === "/api/v1/queue?done_hours=168") {
        return {
          items: [],
          recent_done: [{ repo: "a", issue: 61, title: "Server 7d merge", pr_number: 80, merge_sha: "1234567", merged_at: nowSec - 4 * 86400 }],
        };
      }
      return [];
    },
  });
  vm.runInContext(slice(appSrc, "let loading = false;", "// Closed epic members feed"), s.ctx);

  await s.ctx.refresh(true);
  await s.ctx.refreshDone(168);
  assert.ok(!fetched.some((u) => u.includes("kind=merged")), "server recent_done avoids extra /api/v1/events?kind=merged fetches");
  assert.match(s.host.innerHTML, /done · 7d \(1\)/);
  assert.match(s.host.innerHTML, /<b>a#61<\/b> Server 7d merge/);
});

test("#48: issueVerdicts dedupes shortened, whitespace-normalized, and bare-SHA last_verdict without inflating count", () => {
  const evs = [
    {
      seq: 20,
      kind: "verdict",
      repo: "a",
      issue: 3,
      ts: NOW48 - 120,
      data: { body: "FAIL: unit tests failed on edge case\nsecond line of details", head_sha: "abc1234", pr: 11 },
    },
  ];
  // Truncated with ellipsis -> deduped
  const truncEllipsis = pure.issueVerdicts(
    { repo: "a", issue: 3, last_verdict: "FAIL: unit tests failed on edge…", head_sha: "abc1234", pr_number: 11 },
    evs,
  );
  assert.equal(truncEllipsis.length, 1, "ellipsis-truncated last_verdict does not duplicate event");

  // Whitespace-normalized first-line summary -> deduped
  const firstLine = pure.issueVerdicts(
    { repo: "a", issue: 3, last_verdict: "FAIL:  unit tests failed on edge case", head_sha: "abc1234", pr_number: 11 },
    evs,
  );
  assert.equal(firstLine.length, 1, "whitespace-normalized prefix last_verdict does not duplicate event");

  // Bare FAIL matching same head_sha -> deduped
  const bareSameSha = pure.issueVerdicts(
    { repo: "a", issue: 3, last_verdict: "FAIL", head_sha: "abc1234", pr_number: 11 },
    evs,
  );
  assert.equal(bareSameSha.length, 1, "bare FAIL matching same head_sha does not duplicate event");
});

test("#48: index.html includes responsive 390px-safe CSS for lane telemetry, done section, verdicts, and backlog", () => {
  const html = fs.readFileSync(path.join(process.cwd(), "dist/index.html"), "utf8");
  for (const pat of [
    /\.lane-meta\{[^}]*flex-wrap:wrap[^}]*max-width:100%/,
    /\.lane-meta \.lbl,\.lane-meta-row \.lbl\{[^}]*max-width:100%[^}]*text-overflow:ellipsis/,
    /\.lane-hdr\{/,
    /\.lane-confirm\{[^}]*flex-wrap:wrap/,
    /\.done-sec\{/,
    /\.done-sum\{/,
    /\.verd-body\.bad\{/,
    /\.bl-bar\{[^}]*flex-wrap:wrap/,
  ]) {
    assert.match(html, pat, `index.html missing ${pat}`);
  }
});

// ---- #47: Settings order (push alerts & limits first), collapsed colour schemes, push timeout & retry ----
function fakeTimers() {
  let nextId = 1;
  const pending = new Map();
  return {
    timers: {
      setTimeout: (fn) => { const id = nextId++; pending.set(id, fn); return id; },
      clearTimeout: (id) => { pending.delete(id); },
    },
    fireAll: () => {
      for (const [id, fn] of [...pending.entries()]) {
        pending.delete(id);
        fn();
      }
    },
    size: () => pending.size,
  };
}

test("#47: Settings puts push alerts & limits at the top and collapses all colour schemes behind a summary row", () => {
  const schemesMatch = appSrc.match(/const SCHEMES = (\[[\s\S]*?\]);/);
  assert.ok(schemesMatch, "SCHEMES array found in app.js");
  const allSchemes = vm.runInNewContext(schemesMatch[1]);
  assert.ok(allSchemes.length >= 12, `expected >= 12 schemes, got ${allSchemes.length}`);

  const s = sheetSandbox({ status: NESTED_STATUS, scheme: "dracula" });
  let opened = null;
  const applied = [];
  let closed = 0;
  let pushBound = 0;
  const schemeRows = allSchemes.map((sc) => {
    const ls = {};
    return {
      dataset: { setScheme: sc.id },
      addEventListener: (k, f) => { ls[k] = f; },
      click: () => ls.click?.(),
    };
  });
  const fakePushRow = { marker: true };
  const root = {
    querySelector: (sel) => (sel === "[data-push-toggle]" ? fakePushRow : null),
    querySelectorAll: (sel) => (sel === "[data-set-scheme]" ? schemeRows : []),
  };
  Object.assign(s.ctx, {
    PACKS: ["farm", "bush", "garden", "kitchen", "terminal"],
    SCHEMES: allSchemes,
    window: {},
    pushSupported: () => true,
    pushLabel: push.pushLabel,
    openSheet: (title, html, bind) => { opened = { title, html }; bind?.(root); },
    openHostSheet() {},
    bindPushRow: (r) => { assert.equal(r, fakePushRow); pushBound++; },
    closeSheet: () => { closed++; },
    applyPack() {},
    applyScheme: (id) => applied.push(id),
  });
  vm.runInContext(slice(appSrc, "function openSettingsSheet(", "// Web Push opt-in"), s.ctx);
  s.ctx.openSettingsSheet();

  assert.equal(pushBound, 1, "push row bound when push is supported");
  const html = opened.html;
  const iPush = html.indexOf("data-push-toggle");
  const iLimits = html.indexOf("data-open-limits");
  const iScheme = html.indexOf("data-scheme-picker");
  const iPack = html.indexOf("data-set-pack");
  assert.ok(iPush >= 0 && iLimits > iPush && iScheme > iLimits && iPack > iScheme,
    "Settings order must be: push alerts -> limits -> collapsed colour scheme -> sprite pack");

  assert.match(html, /<details class="sch-fold" data-scheme-picker>/, "colour scheme picker starts collapsed (no open attr)");
  assert.ok(!/<details[^>]*data-scheme-picker[^>]*\bopen\b/.test(html), "colour scheme picker must not be open by default");
  assert.match(html, /colour scheme[\s\S]*data-scheme-current>Dracula<\/span>[\s\S]*▸/, "summary row shows current scheme and chevron");
  for (const sc of allSchemes) {
    assert.ok(html.includes(`data-set-scheme="${sc.id}"`), `scheme ${sc.id} missing from collapsed picker`);
  }
  const nordRow = schemeRows.find((r) => r.dataset.setScheme === "nord");
  nordRow.click();
  assert.deepEqual(applied, ["nord"]);
  assert.equal(closed, 1);
});

test("#47: pushStatus surfaces vapid-key errors and timeouts when unsubscribed, and aborts hung fetches", async () => {
  const flush = async () => { for (let i = 0; i < 8; i++) await Promise.resolve(); };
  // 1. Immediate error when unsubscribed -> rejects instead of hiding behind `off`
  const errRig = pushRig({ subscribed: false, keyFails: true });
  await assert.rejects(push.pushStatus(errRig.deps), /key lookup down/);

  // 2. Hung /vapid-key when unsubscribed -> times out and aborts signal
  const clock1 = fakeTimers();
  let seenSignal = null;
  let enter1;
  const entered1 = new Promise((r) => { enter1 = r; });
  const hungApi = (onEnter) => async (p, o = {}) => {
    if (p.endsWith("/vapid-key")) {
      seenSignal = o.signal;
      onEnter();
      return new Promise(() => {});
    }
    return {};
  };
  const base1 = pushRig({ subscribed: false });
  const p1 = push.pushStatus({ ...base1.deps, api: hungApi(enter1), timeoutMs: 5000, timers: clock1.timers });
  await entered1;
  await flush();
  assert.equal(clock1.size(), 1, "only the hung vapid-key timer remains pending");
  clock1.fireAll();
  await assert.rejects(p1, /push key timed out/);
  assert.equal(seenSignal?.aborted, true, "hung vapid-key fetch aborted on timeout");

  // 3. Hung /vapid-key when ALREADY subscribed -> resolves {on:true, enabled:false} instead of hanging on `…`
  const clock2 = fakeTimers();
  let enter2;
  const entered2 = new Promise((r) => { enter2 = r; });
  const base2 = pushRig({ subscribed: true });
  const p2 = push.pushStatus({ ...base2.deps, api: hungApi(enter2), timeoutMs: 5000, timers: clock2.timers });
  await entered2;
  await flush();
  assert.equal(clock2.size(), 1, "only the hung vapid-key timer remains pending");
  clock2.fireAll();
  assert.deepEqual(await p2, { on: true, enabled: false });
});

test("#47: enablePush and disablePush time out on hung /vapid-key or /subscribe and clean up new subscriptions", async () => {
  const flush = async () => { for (let i = 0; i < 8; i++) await Promise.resolve(); };

  // 1. Hung /vapid-key during enablePush
  const clock1 = fakeTimers();
  let sig1 = null;
  let enter1;
  const entered1 = new Promise((r) => { enter1 = r; });
  const r1 = pushRig();
  const p1 = push.enablePush({
    ...r1.deps,
    api: async (p, o = {}) => {
      if (p.endsWith("/vapid-key")) { sig1 = o.signal; enter1(); return new Promise(() => {}); }
      return r1.deps.api(p, o);
    },
    timeoutMs: 5000,
    timers: clock1.timers,
  });
  await entered1;
  await flush();
  clock1.fireAll();
  await assert.rejects(p1, /push key timed out/);
  assert.equal(sig1?.aborted, true);

  // 2. Hung POST /subscribe during enablePush -> times out, aborts, and unsubscribes newly created browser sub
  const clock2 = fakeTimers();
  let sig2 = null;
  let enter2;
  const entered2 = new Promise((r) => { enter2 = r; });
  const r2 = pushRig();
  const p2 = push.enablePush({
    ...r2.deps,
    api: async (p, o = {}) => {
      if (o.method === "POST") { sig2 = o.signal; enter2(); return new Promise(() => {}); }
      return r2.deps.api(p, o);
    },
    timeoutMs: 5000,
    timers: clock2.timers,
  });
  await entered2;
  await flush();
  clock2.fireAll();
  await assert.rejects(p2, /push subscribe timed out/);
  assert.equal(sig2?.aborted, true);
  assert.deepEqual(r2.log.at(-1), ["unsubscribe", "https://push.example/new"], "timed-out POST drops newly created subscription");

  // 3. Hung DELETE /subscribe during disablePush -> times out and keeps browser subscription
  const clock3 = fakeTimers();
  let enter3;
  const entered3 = new Promise((r) => { enter3 = r; });
  const r3 = pushRig({ subscribed: true });
  const p3 = push.disablePush({
    ...r3.deps,
    api: async (p, o = {}) => {
      if (o.method === "DELETE") { enter3(); return new Promise(() => {}); }
      return r3.deps.api(p, o);
    },
    timeoutMs: 5000,
    timers: clock3.timers,
  });
  await entered3;
  await flush();
  clock3.fireAll();
  await assert.rejects(p3, /push unsubscribe timed out/);
  assert.ok(!r3.log.some((l) => l[0] === "unsubscribe"), "timed-out DELETE keeps browser subscribed");
});

test("#47: pushLabel shows clear retry copy for timed-out and failed states", () => {
  assert.equal(push.pushLabel(null), "…");
  assert.equal(push.pushLabel({ error: "push key timed out" }), "timed out · retry ↻");
  assert.equal(push.pushLabel({ error: "502" }), "failed · retry ↻");
  assert.equal(push.pushLabel({ on: false, enabled: true, error: "push subscribe timed out" }), "timed out · retry ↻");
});

test("#47: bindPushRow displays tappable retry on failed/timed-out load and failed subscribe, then recovers on tap", async () => {
  function makeClassList() {
    const set = new Set();
    return {
      add: (c) => set.add(c),
      remove: (c) => set.delete(c),
      toggle: (c, on) => (on ? set.add(c) : set.delete(c)),
      has: (c) => set.has(c),
    };
  }
  function makeRow() {
    const val = { textContent: "…", classList: makeClassList() };
    const errEl = { textContent: "", hidden: true };
    const handlers = {};
    const row = {
      dataset: {},
      querySelector: (sel) => (sel === "[data-push-state]" ? val : sel === "[data-push-err]" ? errEl : null),
      addEventListener: (k, f) => { handlers[k] = f; },
    };
    return { row, val, errEl, click: () => handlers.click?.() };
  }
  const flush = async () => { for (let i = 0; i < 8; i++) await Promise.resolve(); };

  let statusImpl = async () => { throw new Error("push key timed out"); };
  let enableImpl = async () => ({ on: true, enabled: true });
  let disableImpl = async () => ({ on: false });
  const toasts = [];
  const ctx = vm.createContext({
    navigator: {},
    window: {},
    api: () => {},
    console: { warn() {} },
    pushStatus: (d) => statusImpl(d),
    enablePush: (d) => enableImpl(d),
    disablePush: (d) => disableImpl(d),
    pushLabel: push.pushLabel,
    showToast: (msg, tone) => toasts.push([msg, tone]),
  });
  vm.runInContext(slice(appSrc, "function bindPushRow(", "async function toggleRepoPause("), ctx);

  const ui = makeRow();
  ctx.bindPushRow(ui.row);
  assert.equal(ui.val.textContent, "…", "starts in loading state");
  await flush();

  // Initial load timed out -> shows tappable retry state instead of staying on `…`
  assert.equal(ui.val.textContent, "timed out · retry ↻");
  assert.equal(ui.val.classList.has("bad"), true);
  assert.equal(ui.errEl.textContent, "push key timed out");
  assert.equal(ui.errEl.hidden, false);

  // User taps row to retry -> pushStatus succeeds -> transitions to `off`
  statusImpl = async () => ({ on: false, enabled: true });
  await ui.click();
  assert.equal(ui.val.textContent, "off");
  assert.equal(ui.val.classList.has("bad"), false);
  assert.equal(ui.errEl.hidden, true);

  // User taps row to enable -> /subscribe times out -> re-reads status and shows retry state + toast
  let statusReads = 0;
  statusImpl = async () => { statusReads++; return { on: false, enabled: true }; };
  enableImpl = async () => { throw new Error("push subscribe timed out"); };
  await ui.click();
  assert.equal(statusReads, 1, "re-reads pushStatus after failed subscribe");
  assert.equal(ui.val.textContent, "timed out · retry ↻");
  assert.equal(ui.val.classList.has("bad"), true);
  assert.equal(ui.errEl.textContent, "push subscribe timed out");
  assert.deepEqual(toasts.at(-1), ["alerts: push subscribe timed out", "r"]);

  // User taps row again to retry subscribe -> succeeds -> shows `● on`
  enableImpl = async () => ({ on: true, enabled: true });
  await ui.click();
  assert.equal(ui.val.textContent, "● on");
  assert.equal(ui.val.classList.has("bad"), false);
  assert.equal(ui.errEl.hidden, true);
});

test("#47: index.html includes 390px-safe CSS for the collapsible colour scheme picker and push error tone", () => {
  const html = fs.readFileSync(path.join(process.cwd(), "dist/index.html"), "utf8");
  assert.match(html, /\.rv\.bad\{color:var\(--r\)\}/);
  assert.match(html, /\.sch-fold>summary\{[^}]*display:flex[^}]*list-style:none/);
  assert.match(html, /\.sch-cur\{[^}]*min-width:0[^}]*overflow:hidden[^}]*text-overflow:ellipsis/);
  assert.match(html, /\.sch-fold\[open\] \.sch-tw\{transform:rotate\(90deg\)\}/);
});

// ---- #58: 4th bottom tab [jobs] with schedule/ratchet rows, metrics, fleet ops, and 1-tap async [run] ----
const NOW_58 = 1_700_100_000;
const SAMPLE_JOBS_58 = [
  {
    repo: "drover",
    job: "nightly",
    kind: "builtin",
    builtin: true,
    ratchet: false,
    enabled: true,
    repo_paused: false,
    interval_secs: 86400,
    last_run_at: NOW_58 - 4 * 3600,
    next_run_at: NOW_58 + 20 * 3600,
    due: false,
    status: "ok",
    last_summary: "all nightly checks green",
  },
  {
    repo: "drover",
    job: "speed-app",
    kind: "ratchet",
    builtin: false,
    ratchet: true,
    enabled: true,
    repo_paused: false,
    interval_secs: 604800,
    last_run_at: NOW_58 - 2 * 86400,
    next_run_at: NOW_58 + 5 * 86400,
    due: false,
    status: "ok",
    open_issue: 42,
    metrics: [
      { name: "status-ms", value: 14, prev_value: 22, unit: "ms", better: "lower", slipped: false, history: [25, 22, 14] },
      { name: "bundle-kb", value: 58, prev_value: 49, unit: "KB", better: "lower", slipped: true },
    ],
  },
  {
    repo: "drover",
    job: "invariants",
    kind: "ratchet",
    builtin: false,
    ratchet: true,
    enabled: true,
    repo_paused: false,
    interval_secs: 604800,
    last_run_at: NOW_58 - 8 * 86400,
    next_run_at: NOW_58 - 3600,
    due: true,
    status: "skipped",
    skip_reason: "no recipe",
    metrics: [],
  },
  {
    repo: "drover",
    job: "hotspots",
    kind: "builtin",
    builtin: true,
    ratchet: false,
    enabled: true,
    repo_paused: false,
    interval_secs: 86400,
    last_run_at: NOW_58 - 300,
    next_run_at: NOW_58 + 86100,
    due: false,
    status: "running",
    active_lane: "drv-drover-job-hotspots",
  },
  {
    repo: "archived-repo",
    job: "nightly",
    kind: "builtin",
    builtin: true,
    ratchet: false,
    enabled: true,
    repo_paused: true,
    interval_secs: 86400,
    last_run_at: NOW_58 - 10 * 86400,
    next_run_at: NOW_58,
    due: true,
    status: "error",
    last_summary: "exit code 1",
  },
];

test("#58: index.html has 4 bottom tabs including [jobs] and 390px-safe responsive nav + jobs CSS", () => {
  const html = fs.readFileSync(path.join(process.cwd(), "dist/index.html"), "utf8");
  const navMatch = html.match(/<nav id="nav"[^>]*>([\s\S]*?)<\/nav>/);
  assert.ok(navMatch, "#nav exists in index.html");
  const tabs = [...navMatch[1].matchAll(/data-tab="([^"]+)"/g)].map((m) => m[1]);
  assert.deepEqual(tabs, ["queue", "events", "lanes", "jobs"]);
  assert.ok(!tabs.includes("threads"), "threads tab stays removed");
  assert.match(navMatch[1], /id="nav-jobs"/);
  assert.match(html, /#nav a\{[^}]*min-width:0/);
  assert.match(html, /@media \(max-width:430px\)\{#nav a>span\{[^}]*font-size:12px/);
  assert.match(html, /\.jobs-ops\{[^}]*display:flex[^}]*flex-wrap:wrap/);
  assert.match(html, /\.job-meta\{[^}]*flex-wrap:wrap/);
  const m = html.match(/\/app\.js\?v=(\d+)/);
  assert.ok(m && Number(m[1]) >= 26, `app.js cache buster bumped (got ${m?.[0]})`);
});

test("#58: pure cadence, timing, status reconciliation, metric trends, open_issue and repo grouping", () => {
  assert.deepEqual(pure.TABS, ["queue", "events", "lanes", "jobs"]);
  assert.deepEqual(pure.FLEET_OPS.map((o) => [o.id, o.path]), [
    ["housekeep", "/api/v1/ops/housekeep"],
    ["mirror", "/api/v1/ops/mirror-sync"],
    ["watch", "/api/v1/ops/mirror-watch"],
    ["run-due", "/api/v1/ops/jobs-run"],
  ]);
  assert.deepEqual(pure.normalizeJobsPayload([{ repo: "a", job: "nightly" }]), [{ repo: "a", job: "nightly" }]);
  assert.deepEqual(pure.normalizeJobsPayload({ jobs: [{ repo: "a", job: "nightly" }] }), [{ repo: "a", job: "nightly" }]);
  assert.deepEqual(pure.normalizeJobsPayload(null), []);

  assert.equal(pure.fmtCadence(86400), "24h");
  assert.equal(pure.fmtCadence(604800), "7d");
  assert.equal(pure.fmtCadence(43200), "12h");
  assert.equal(pure.fmtCadence(1800), "30m");
  assert.equal(pure.fmtCadence(5400), "1h30m", "90-minute cadence does not round up to 2h");
  assert.equal(pure.fmtCadence(129600), "1d12h", "36-hour cadence does not round up to 2d");
  assert.equal(pure.fmtCadence(90), "1m30s", "90-second cadence does not round up to 2m");
  assert.equal(pure.fmtCadence(0), "");

  assert.deepEqual(pure.jobTiming(SAMPLE_JOBS_58[0], NOW_58), { lastText: "last 4h", nextText: "next 20h", due: false });
  assert.deepEqual(pure.jobTiming(SAMPLE_JOBS_58[2], NOW_58), { lastText: "last 8d", nextText: "due now", due: true });
  assert.deepEqual(pure.jobTiming(SAMPLE_JOBS_58[3], NOW_58, true), { lastText: "last 5m", nextText: "running now", due: false });
  assert.deepEqual(pure.jobTiming(SAMPLE_JOBS_58[3], NOW_58, false), { lastText: "last 5m", nextText: "next 23h", due: false }, "reconciled non-running overrides stale status/active_lane");
  assert.deepEqual(pure.jobTiming(SAMPLE_JOBS_58[4], NOW_58), { lastText: "last 10d", nextText: "paused", due: false });
  assert.deepEqual(pure.jobTiming({ enabled: false }, NOW_58), { lastText: "never run", nextText: "disabled", due: false });

  // Manual / one-shot jobs without interval_secs or next_run_at must never show "due now" forever
  assert.deepEqual(pure.jobTiming({ repo: "drover", job: "oneshot", enabled: true }, NOW_58), { lastText: "never run", nextText: "manual", due: false });
  assert.deepEqual(pure.jobTiming({ repo: "drover", job: "oneshot", enabled: true, interval_secs: 0, last_run_at: NOW_58 - 7200 }, NOW_58), { lastText: "last 2h", nextText: "manual", due: false });
  assert.deepEqual(pure.jobTiming({ repo: "drover", job: "scheduled-new", enabled: true, interval_secs: 86400 }, NOW_58), { lastText: "never run", nextText: "due now", due: true });
  assert.deepEqual(pure.jobTiming({ repo: "drover", job: "scheduled-new", enabled: true, interval_secs: 86400, due: false }, NOW_58), { lastText: "never run", nextText: "scheduled", due: false });

  // idle / asleep lanes do NOT count as live for one-shot job lanes
  assert.equal(pure.isJobLaneLive({ name: "drv-drover-job-x", state: "running" }), true);
  assert.equal(pure.isJobLaneLive({ name: "drv-drover-job-x", state: "working" }), true);
  assert.equal(pure.isJobLaneLive({ name: "drv-drover-job-x", state: "idle" }), false);
  assert.equal(pure.isJobLaneLive({ name: "drv-drover-job-x", state: "asleep" }), false);
  assert.equal(pure.isJobLaneLive({ name: "drv-drover-job-x", state: "running", exit: 0 }), false);

  // Live lane reconciles running status even if job.status hasn't flipped yet
  const effFromLane = pure.effectiveJobStatus(
    { repo: "drover", job: "nightly", status: "ok" },
    [{ name: "drv-drover-job-nightly", state: "running" }],
  );
  assert.deepEqual(effFromLane, { status: "running", activeLane: "drv-drover-job-nightly", isRunning: true });
  const effOptimistic = pure.effectiveJobStatus(
    { repo: "drover", job: "nightly", status: "ok" },
    [],
    new Set(["drover/nightly"]),
  );
  assert.equal(effOptimistic.status, "running");
  assert.equal(effOptimistic.isRunning, true);

  // Dead / exited / idle / asleep / stale lanes must NOT keep a job stuck as running (so it can be re-run)
  const effDead = pure.effectiveJobStatus(
    { repo: "drover", job: "hotspots", status: "running", active_lane: "drv-drover-job-hotspots" },
    [{ name: "drv-drover-job-hotspots", state: "dead" }],
  );
  assert.deepEqual(effDead, { status: "error", activeLane: "", isRunning: false });

  // Named dead lane takes precedence over previous saved "ok" status
  const effDeadNamedOverridesSaved = pure.effectiveJobStatus(
    { repo: "drover", job: "hotspots", status: "ok", active_lane: "drv-drover-job-hotspots" },
    [{ name: "drv-drover-job-hotspots", state: "dead" }],
  );
  assert.deepEqual(effDeadNamedOverridesSaved, { status: "error", activeLane: "", isRunning: false });

  // Named exited-0 lane also takes precedence over previous saved "error" status
  const effCleanNamedOverridesError = pure.effectiveJobStatus(
    { repo: "drover", job: "hotspots", status: "error", active_lane: "drv-drover-job-hotspots" },
    [{ name: "drv-drover-job-hotspots", state: "exited", exit: 0 }],
  );
  assert.deepEqual(effCleanNamedOverridesError, { status: "ok", activeLane: "", isRunning: false });

  // Completed job without active_lane keeps its saved status even if an old dead expected-name lane lingers
  const effCompletedSavedKept = pure.effectiveJobStatus(
    { repo: "drover", job: "hotspots", status: "ok" },
    [{ name: "drv-drover-job-hotspots", state: "dead" }],
  );
  assert.deepEqual(effCompletedSavedKept, { status: "ok", activeLane: "", isRunning: false });

  // Idle / asleep job lanes are not live and clear "running"
  const effIdleLane = pure.effectiveJobStatus(
    { repo: "drover", job: "hotspots", status: "running", active_lane: "drv-drover-job-hotspots" },
    [{ name: "drv-drover-job-hotspots", state: "idle" }],
  );
  assert.deepEqual(effIdleLane, { status: "ok", activeLane: "", isRunning: false });

  const effAsleepLane = pure.effectiveJobStatus(
    { repo: "drover", job: "hotspots", status: "running", active_lane: "drv-drover-job-hotspots" },
    [{ name: "drv-drover-job-hotspots", state: "asleep" }],
  );
  assert.deepEqual(effAsleepLane, { status: "ok", activeLane: "", isRunning: false });

  const effIdleFailedExit = pure.effectiveJobStatus(
    { repo: "drover", job: "hotspots", status: "ok", active_lane: "drv-drover-job-hotspots" },
    [{ name: "drv-drover-job-hotspots", state: "idle", exit: 1 }],
  );
  assert.deepEqual(effIdleFailedExit, { status: "error", activeLane: "", isRunning: false });

  const effExitedFail = pure.effectiveJobStatus(
    { repo: "drover", job: "hotspots", status: "running", active_lane: "drv-drover-job-hotspots" },
    [{ name: "drv-drover-job-hotspots", state: "working", exit: 1 }],
  );
  assert.deepEqual(effExitedFail, { status: "error", activeLane: "", isRunning: false });

  const effExitedClean = pure.effectiveJobStatus(
    { repo: "drover", job: "hotspots", status: "running", active_lane: "drv-drover-job-hotspots" },
    [{ name: "drv-drover-job-hotspots", state: "exited", exit: 0 }],
  );
  assert.deepEqual(effExitedClean, { status: "ok", activeLane: "", isRunning: false });

  const effExpectedDead = pure.effectiveJobStatus(
    { repo: "drover", job: "hotspots", status: "running" },
    [{ name: "drv-drover-job-hotspots", state: "failed" }],
  );
  assert.deepEqual(effExpectedDead, { status: "error", activeLane: "", isRunning: false });

  // Multiple matching dead lanes: pick active_lane first, otherwise the newest (old exit-0 must not hide a newer crash)
  const effMultiNewestCrash = pure.effectiveJobStatus(
    { repo: "drover", job: "hotspots", status: "running" },
    [
      { name: "drv-drover-job-hotspots", state: "exited", exit: 0, since: NOW_58 - 7200 },
      { name: "drv-drover-job-hotspots", state: "dead", since: NOW_58 - 60 },
    ],
  );
  assert.deepEqual(effMultiNewestCrash, { status: "error", activeLane: "", isRunning: false });

  const effMultiNamedWins = pure.effectiveJobStatus(
    { repo: "drover", job: "hotspots", status: "running", active_lane: "drv-drover-job-hotspots-2" },
    [
      { name: "drv-drover-job-hotspots", state: "exited", exit: 0, since: NOW_58 - 10 },
      { name: "drv-drover-job-hotspots-2", state: "dead", since: NOW_58 - 60 },
    ],
  );
  assert.deepEqual(effMultiNamedWins, { status: "error", activeLane: "", isRunning: false });

  const effStaleReaped = pure.effectiveJobStatus(
    { repo: "drover", job: "hotspots", status: "running", active_lane: "drv-drover-job-hotspots" },
    [],
  );
  assert.deepEqual(effStaleReaped, { status: "error", activeLane: "", isRunning: false });

  const effRerunDead = pure.effectiveJobStatus(
    { repo: "drover", job: "hotspots", status: "running", active_lane: "drv-drover-job-hotspots" },
    [{ name: "drv-drover-job-hotspots", state: "dead" }],
    new Set(["drover/hotspots"]),
  );
  assert.deepEqual(effRerunDead, { status: "running", activeLane: "", isRunning: true });

  // When lane list is available and has no live lane for the job, treat status:"running" as stale
  const effStaleRunningNoLane = pure.effectiveJobStatus(
    { repo: "drover", job: "prune", status: "running" },
    [],
  );
  assert.deepEqual(effStaleRunningNoLane, { status: "error", activeLane: "", isRunning: false });

  const effNoLanesArg = pure.effectiveJobStatus(
    { repo: "drover", job: "hotspots", status: "running", active_lane: "drv-drover-job-hotspots" },
  );
  assert.deepEqual(effNoLanesArg, { status: "running", activeLane: "drv-drover-job-hotspots", isRunning: true });

  assert.deepEqual(pure.jobToneTag({ ratchet: true }), { text: "ratchet", cls: "jtag-ratchet" });
  assert.deepEqual(pure.jobToneTag({ builtin: true }), { text: "built-in", cls: "jtag-builtin" });
  assert.equal(pure.jobToneTag({ kind: "agent" }), null);

  // Ratchet metric trends: improved sage ↓, slipped terracotta ↑, higher-is-better, steady muted
  const imp = pure.metricTrend({ name: "status-ms", value: 14, prev_value: 22, unit: "ms", better: "lower", slipped: false });
  assert.equal(imp.tone, "g");
  assert.equal(imp.label, "status-ms 14ms ↓");
  const reg = pure.metricTrend({ name: "status-ms", value: 28, prev_value: 14, unit: "ms", better: "lower", slipped: true });
  assert.equal(reg.tone, "r");
  assert.equal(reg.label, "status-ms 28ms slipped ↑");
  const cov = pure.metricTrend({ name: "mut-score", value: 88, prev_value: 80, unit: "%", better: "higher", slipped: false });
  assert.equal(cov.tone, "g");
  assert.equal(cov.label, "mut-score 88% ↑");
  const steady = pure.metricTrend({ name: "src-lines", value: 420, unit: "lines" });
  assert.equal(steady.tone, "m");
  assert.equal(steady.label, "src-lines 420 lines");

  assert.deepEqual(pure.jobOpenIssue({ open_issue: 42 }), { number: 42, title: "", url: "" });
  assert.deepEqual(pure.jobOpenIssue({ open_issue: { number: 7, title: "speed up", url: "https://x/7" } }), { number: 7, title: "speed up", url: "https://x/7" });
  assert.equal(pure.jobOpenIssue({ open_issue: null }), null);

  const grouped = pure.groupJobsByRepo(
    [
      ...SAMPLE_JOBS_58,
      { repo: "drover", job: "oneshot-manual", enabled: true, status: "ok", last_run_at: NOW_58 - 3600 },
    ],
    [{ name: "drover", paused: false }, { name: "archived-repo", paused: true }],
    [{ name: "drv-drover-job-hotspots", state: "running" }],
    null,
    NOW_58,
  );
  assert.deepEqual(grouped.active.map((g) => g.repo), ["drover"]);
  assert.equal(grouped.active[0].running, 1);
  assert.equal(grouped.active[0].due, 1, "manual one-shot job without next_run_at does not inflate due count");
  assert.deepEqual(grouped.paused.map((g) => g.repo), ["archived-repo"]);

  assert.equal(pure.opsSummary("housekeep", { pruned: 3 }), "housekeep: 3 pruned");
  assert.equal(pure.opsSummary("run due", { started: ["a", "b"] }), "run due: 2 started");
  assert.equal(pure.opsSummary("mirror", { summary: "all synced" }), "mirror: all synced");
  assert.equal(pure.opsSummary("watch", {}), "watch: done");
});

test("#58: fetchJobs degrades gracefully on 404/501 and unwraps array or {jobs} payloads", async () => {
  const ctx = vm.createContext({
    builds: { seen() {} },
    normalizeJobsPayload: pure.normalizeJobsPayload,
  });
  vm.runInContext(slice(appSrc, "/** Soft-failing GET /api/v1/jobs", "function syncSetup()"), ctx);

  const r404 = await ctx.fetchJobs(async () => ({ status: 404, ok: false, headers: { get: () => null } }));
  assert.deepEqual(JSON.parse(JSON.stringify(r404)), { status: "unsupported", jobs: [], error: "" });

  const r501 = await ctx.fetchJobs(async () => ({ status: 501, ok: false, headers: { get: () => null } }));
  assert.deepEqual(JSON.parse(JSON.stringify(r501)), { status: "unsupported", jobs: [], error: "" });

  const r500 = await ctx.fetchJobs(async () => ({ status: 500, ok: false, headers: { get: () => null }, json: async () => ({ error: "db busy" }) }));
  assert.deepEqual(JSON.parse(JSON.stringify(r500)), { status: "error", jobs: null, error: "db busy" });

  const rOk = await ctx.fetchJobs(async () => ({ status: 200, ok: true, headers: { get: () => null }, json: async () => ({ jobs: SAMPLE_JOBS_58 }) }));
  assert.equal(rOk.status, "ok");
  assert.equal(rOk.jobs.length, SAMPLE_JOBS_58.length);
});

function jobsSandbox(overrides = {}) {
  const main = { innerHTML: "" };
  const sheet = overrides.sheet || { hidden: true };
  const sheetBody = overrides.sheetBody || { scrollTop: 0 };
  const clicks = {};
  const timers = new Map();
  let nextTimerId = 1;
  const makeEl = (sel, dataset = {}) => {
    const ls = {};
    return {
      dataset,
      addEventListener: (k, f) => { ls[k] = f; },
      click: (ev = { stopPropagation() {} }) => ls.click?.(ev),
    };
  };
  const state = {
    tab: "jobs",
    repoFilter: "",
    status: { repos: [{ name: "drover", paused: false }, { name: "archived-repo", paused: true }] },
    issues: [{ repo: "drover", number: 42, title: "ratchet: speed-app" }],
    events: [
      { seq: 99, ts: NOW_58 - 120, repo: "drover", kind: "job-nightly", actor: "daemon", data: { status: "ok", detail: "nightly green tail" } },
    ],
    lanes: [{ name: "drv-drover-job-hotspots", state: "running" }],
    jobs: SAMPLE_JOBS_58,
    jobsStatus: "ok",
    jobsError: "",
    jobsPausedExpanded: false,
    jobRunning: new Set(),
    opsBusy: new Set(),
    ...overrides.state,
  };
  const calls = { laneTail: [], jobSheet: [], issueSheet: [], toasts: [], refresh: 0, api: [], storage: {} };
  const localStorage = {
    setItem: (k, v) => { calls.storage[k] = v; },
    getItem: (k) => calls.storage[k] ?? null,
  };
  const ctx = vm.createContext({
    state,
    ...pure,
    localStorage,
    builds: { seen() {} },
    Date,
    setTimeout: (fn, ms) => {
      const id = nextTimerId++;
      timers.set(id, { fn, ms });
      return id;
    },
    clearTimeout: (id) => { timers.delete(id); },
    esc: (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c])),
    trunc: (s, n) => (String(s ?? "").length > n ? String(s).slice(0, n - 1) + "…" : String(s ?? "")),
    relAge: (ts) => pure.fmtAge(ts, NOW_58),
    sparkSvg: () => "<svg class=\"spark\"></svg>",
    laneLogHtml: (t) => `<div class="lane-log">${String(t).replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" }[c]))}</div>`,
    $: (sel) => (sel === "#main" ? main : sel === "#sheet" ? sheet : sel === "#sheet-body" ? sheetBody : null),
    document: {
      querySelector: (sel) => {
        if (overrides.querySelector) {
          const hit = overrides.querySelector(sel);
          if (hit !== undefined) return hit;
        }
        const el = makeEl(sel);
        clicks[sel] = el;
        return el;
      },
      querySelectorAll: (sel) => {
        const list = overrides.elements?.[sel] || [];
        clicks[sel] = list;
        return list;
      },
    },
    api: async (p, o) => {
      calls.api.push([p, o]);
      if (overrides.api) return overrides.api(p, o);
      return { ok: true, pruned: 2 };
    },
    showToast: (msg, tone) => calls.toasts.push([msg, tone]),
    refresh: async (...args) => {
      calls.refresh++;
      if (overrides.refresh) return overrides.refresh(...args);
    },
    syncHeader: () => {},
    openLaneTail: (name) => calls.laneTail.push(name),
    openIssueSheet: (it) => calls.issueSheet.push(it),
    openSheet: (title, html, bind) => { calls.jobSheet.push({ title, html, bind }); },
    closeSheet: () => {},
  });
  vm.runInContext(slice(appSrc, "function jobDotTone(", "function openSheet("), ctx);
  const flushTimers = () => {
    for (const [id, t] of [...timers.entries()]) {
      timers.delete(id);
      t.fn();
    }
  };
  return { ctx, state, main, sheet, sheetBody, clicks, calls, timers, flushTimers, makeEl };
}

test("#58: renderJobs renders fleet ops, active repo pills, collapsed paused repos, metrics, issues and 1-tap [run]", () => {
  const { ctx, state, main, clicks, calls } = jobsSandbox();
  ctx.renderJobs(NOW_58);

  // 1. Top fleet-ops strip
  for (const [id, label] of [["housekeep", "housekeep"], ["mirror", "mirror"], ["watch", "watch"], ["run-due", "run due"]]) {
    assert.match(main.innerHTML, new RegExp(`data-fleet-op="${id}"[^>]*><span>${label}<\\/span>`));
  }
  // 2. Active repo pills + collapsed paused repos disclosure
  assert.match(main.innerHTML, /data-job-repo="drover"[^>]*><span>● drover 4 · 1▶<\/span>/);
  assert.ok(!main.innerHTML.includes('data-job-repo="archived-repo"'), "paused repo hidden from active filter pills");
  assert.match(main.innerHTML, /data-jobs-paused-toggle aria-expanded="false"[\s\S]*paused repos \(1\) ▸/);
  assert.ok(!main.innerHTML.includes('data-jobs-paused-list'), "paused repos list collapsed by default");

  // 3. Compact 1-row-per-job details: tone tags, cadence, last/next/due, metrics, open_issue, [run]
  assert.match(main.innerHTML, /<b>nightly<\/b>[\s\S]*jtag-builtin">built-in<\/span>[\s\S]*jcad">24h<\/span>[\s\S]*jst-ok">ok<\/span>[\s\S]*last 4h · next 20h/);
  assert.match(main.innerHTML, /<b>speed-app<\/b>[\s\S]*jtag-ratchet">ratchet<\/span>[\s\S]*jcad">7d<\/span>[\s\S]*data-job-issue-num="42"[^>]*>#42<\/button>/);
  assert.match(main.innerHTML, /class="jmet g">status-ms 14ms ↓<\/span>/);
  assert.match(main.innerHTML, /class="jmet r">bundle-kb 58KB slipped ↑<\/span>/);
  assert.match(main.innerHTML, /<b>invariants<\/b>[\s\S]*class="jdue">due now<\/span>[\s\S]*class="jmet m">skip: no recipe<\/span>/);
  assert.match(main.innerHTML, /data-job-run-repo="drover" data-job-run-name="nightly"><span>run<\/span>/);
  assert.match(main.innerHTML, /data-job-run-repo="drover" data-job-run-name="hotspots" aria-busy="true" disabled><span>running<\/span>/);

  // Expanding [paused repos (1) ▸] reveals archived-repo and persists state
  clicks["[data-jobs-paused-toggle]"].click();
  assert.equal(state.jobsPausedExpanded, true);
  assert.equal(calls.storage["drover.jobs-paused-expanded"], "1");
  assert.match(main.innerHTML, /data-jobs-paused-toggle aria-expanded="true"[\s\S]*paused repos \(1\) ▾/);
  assert.match(main.innerHTML, /data-jobs-paused-list[\s\S]*archived-repo \(1\)/);
});

test("#58: tapping a running job opens its lane log drawer; non-running opens the job detail sheet", () => {
  const rowRunning = { dataset: { jobRepoRow: "drover", jobName: "hotspots" }, addEventListener(k, f) { this[k] = f; } };
  const rowIdle = { dataset: { jobRepoRow: "drover", jobName: "speed-app" }, addEventListener(k, f) { this[k] = f; } };
  const issBtn = { dataset: { jobIssueRepo: "drover", jobIssueNum: "42" }, addEventListener(k, f) { this[k] = f; } };
  const { ctx, calls } = jobsSandbox({
    elements: {
      "[data-job-name]": [rowRunning, rowIdle],
      "[data-job-issue-num]": [issBtn],
    },
  });
  ctx.renderJobs(NOW_58);

  rowRunning.click();
  assert.deepEqual(calls.laneTail, ["drv-drover-job-hotspots"], "running job row opens its lane log drawer");
  assert.equal(calls.jobSheet.length, 0);

  rowIdle.click();
  assert.equal(calls.jobSheet.length, 1, "non-running job row opens the job detail sheet");
  assert.equal(calls.jobSheet[0].title, "drover · speed-app");
  assert.match(calls.jobSheet[0].html, /ratchet metrics \(2\)/);
  assert.match(calls.jobSheet[0].html, /status-ms[\s\S]*14ms ↓/);
  assert.match(calls.jobSheet[0].html, /bundle-kb[\s\S]*58KB slipped ↑/);
  assert.match(calls.jobSheet[0].html, /<svg class="spark"><\/svg>/);
  assert.match(calls.jobSheet[0].html, /data-sheet-job-issue="42"/);

  let stopped = false;
  issBtn.click({ stopPropagation: () => { stopped = true; } });
  assert.equal(stopped, true, "tapping #42 stops propagation");
  assert.equal(calls.issueSheet.length, 1);
  assert.equal(calls.issueSheet[0].number, 42);
});

test("#58: dead lane clears running state so job can be re-run; empty repoFilter still shows clear chip", () => {
  const rowHotspots = { dataset: { jobRepoRow: "drover", jobName: "hotspots" }, addEventListener(k, f) { this[k] = f; } };
  const { ctx, state, main, calls } = jobsSandbox({
    state: { lanes: [{ name: "drv-drover-job-hotspots", state: "dead" }] },
    elements: { "[data-job-name]": [rowHotspots] },
  });
  ctx.renderJobs(NOW_58);

  assert.match(main.innerHTML, /data-job-repo="drover"[^>]*><span>● drover 4 · 1 due<\/span>/, "dead lane is not counted as running");
  assert.match(main.innerHTML, /<b>hotspots<\/b>[\s\S]*jst-error">error<\/span>[\s\S]*last 5m · next 23h/);
  assert.match(main.innerHTML, /data-job-run-repo="drover" data-job-run-name="hotspots"><span>run<\/span>/, "[run] button enabled so dead-lane job can be re-run");
  assert.ok(!main.innerHTML.includes('data-job-lane="drv-drover-job-hotspots"'), "dead lane not attached as active data-job-lane");

  rowHotspots.click();
  assert.deepEqual(calls.laneTail, [], "tapping dead-lane job does not jump to dead lane tail");
  assert.equal(calls.jobSheet.length, 1, "tapping dead-lane job opens detail sheet");
  assert.match(calls.jobSheet[0].html, /data-sheet-job-run="drover" data-sheet-job-name="hotspots"><span>run now<\/span>/, "sheet [run now] button is enabled");

  state.repoFilter = "no-jobs-repo";
  ctx.renderJobs(NOW_58);
  assert.match(main.innerHTML, /data-job-repo=""><span>repo:no-jobs-repo ×<\/span>/, "filtered repo with 0 scheduled jobs still renders clear chip");
});

test("#58: job detail drawer shows skip reason, ISO metric history ages, last output tail, live refresh, and escapes XSS", () => {
  const iso2h = new Date((NOW_58 - 7200) * 1000).toISOString();
  const iso3m = new Date((NOW_58 - 180) * 1000).toISOString();
  const { ctx } = jobsSandbox();
  const skipHtml = ctx.jobSheetHtml(SAMPLE_JOBS_58[2], { events: [], lanes: [], nowSec: NOW_58 });
  assert.match(skipHtml, /skip reason[\s\S]*no recipe/);

  const nightlyWithHist = {
    ...SAMPLE_JOBS_58[0],
    metric_history: [
      { ts: iso2h, value: 14, unit: "ms" },
      { at: iso3m, value: 18, unit: "ms" },
    ],
  };
  const nightlyHtml = ctx.jobSheetHtml(nightlyWithHist, {
    events: [{ seq: 10, ts: NOW_58 - 60, repo: "drover", kind: "job-nightly", actor: "daemon", data: { status: "ok", detail: "nightly green tail" } }],
    lanes: [],
    nowSec: NOW_58,
  });
  assert.match(nightlyHtml, /data-job-sheet data-job-sheet-repo="drover" data-job-sheet-name="nightly"/);
  assert.match(nightlyHtml, /metric history \(2\)[\s\S]*>2h<[\s\S]*14ms[\s\S]*>3m<[\s\S]*18ms/);
  assert.ok(!nightlyHtml.includes("NaN"), "ISO timestamps in metric history never produce NaN");
  assert.match(nightlyHtml, /last summary[\s\S]*all nightly checks green/);
  assert.match(nightlyHtml, /last output tail[\s\S]*nightly green tail/);

  // Open job sheet refreshes live when state changes (and skips when hidden)
  const marker = { dataset: { jobSheetRepo: "drover", jobSheetName: "nightly" } };
  const liveBox = jobsSandbox({
    sheet: { hidden: false },
    sheetBody: { scrollTop: 42 },
    querySelector: (sel) => (sel === "#sheet-body [data-job-sheet]" ? marker : undefined),
  });
  liveBox.state.lanes = [{ name: "drv-drover-job-nightly", state: "running" }];
  liveBox.ctx.refreshOpenJobSheet();
  assert.equal(liveBox.calls.jobSheet.length, 1, "open job sheet re-renders on refresh");
  assert.match(liveBox.calls.jobSheet[0].html, /jst-running">running<\/span>/);
  assert.match(liveBox.calls.jobSheet[0].html, /data-sheet-job-lane="drv-drover-job-nightly"/);
  assert.equal(liveBox.sheetBody.scrollTop, 42, "preserves sheet scroll position");

  liveBox.sheet.hidden = true;
  liveBox.ctx.refreshOpenJobSheet();
  assert.equal(liveBox.calls.jobSheet.length, 1, "hidden sheet does not re-render");

  // XSS check across both jobRowHtml and jobSheetHtml
  const evilJob = {
    repo: "<img src=x onerror=alert(1)>",
    job: "<script>evil()</script>",
    kind: "<b>k</b>",
    ratchet: true,
    enabled: true,
    interval_secs: 86400,
    status: "skipped",
    skip_reason: "<svg onload=x>",
    last_summary: "<script>sum()</script>",
    last_tail: "<img src=y onerror=z>",
    active_lane: "",
    metrics: [{ name: "<b>m</b>", value: 10, prev_value: 20, unit: "<script>", better: "lower" }],
  };
  const rowHtml = ctx.jobRowHtml(evilJob, { nowSec: NOW_58 });
  const sheetHtml = ctx.jobSheetHtml(evilJob, { nowSec: NOW_58 });
  for (const out of [rowHtml, sheetHtml]) {
    assert.ok(!out.includes("<script>"), "no unescaped <script>");
    assert.ok(!out.includes("<img "), "no unescaped <img>");
    assert.ok(!out.includes("<svg onload"), "no unescaped <svg onload>");
  }
});

test("#58: sparkSvg scales small decimals without a floor of 1 and expands tight ratchet ranges", () => {
  const ctx = vm.createContext({});
  vm.runInContext(slice(appSrc, "function sparkSvg(", "// 1-based scheduling rank"), ctx);

  const tight = ctx.sparkSvg([0.81, 0.85, 0.92], { tight: true });
  const ptsTight = tight.match(/<polyline points="([^"]+)"/)[1].split(" ").map((p) => Number(p.split(",")[1]));
  assert.equal(ptsTight[0], 16, "lowest decimal maps to bottom of sparkline");
  assert.equal(ptsTight[2], 2, "highest decimal maps to top of sparkline");
  assert.ok(ptsTight[1] > 2 && ptsTight[1] < 16, "middle decimal sits between min and max");

  const small = ctx.sparkSvg([0.02, 0.05, 0.1]);
  const ptsSmall = small.match(/<polyline points="([^"]+)"/)[1].split(" ").map((p) => Number(p.split(",")[1]));
  assert.equal(ptsSmall[2], 2, "small decimals scale to their max rather than floor 1");

  const zeros = ctx.sparkSvg([0, 0, 0, 0, 0, 0, 0]);
  assert.ok(!zeros.includes("NaN"), "all-zero series never produces NaN");
});

test("#58: renderJobs degrades gracefully when server does not expose /api/v1/jobs (keeps fleet ops usable)", () => {
  const { ctx, main } = jobsSandbox({ state: { jobsStatus: "unsupported", jobs: [] } });
  ctx.renderJobs(NOW_58);
  assert.match(main.innerHTML, /data-jobs-ops[\s\S]*housekeep[\s\S]*mirror[\s\S]*watch[\s\S]*run due/);
  assert.match(main.innerHTML, /data-jobs-unsupported/);
  assert.ok(!main.innerHTML.includes("data-jobs-repos"), "repo filter pills hidden when /api/v1/jobs unsupported");
});

test("#58: triggerJobRun holds running mark until live lane or timeout, blocks duplicate runs, and clears on errors", async () => {
  const { ctx, state, calls, timers, flushTimers } = jobsSandbox();
  const seen = [];
  await ctx.triggerJobRun("drover", "nightly", async (url, opts) => {
    seen.push([url, opts.method, opts.body]);
    assert.equal(state.jobRunning.has("drover/nightly"), true, "marks jobRunning while POST is in flight");
    return { status: 202, ok: true, headers: { get: () => null }, json: async () => ({ ok: true, started: true }) };
  });
  assert.deepEqual(seen[0], ["/api/v1/jobs/drover/nightly/run", "POST", JSON.stringify({ force: true })]);
  assert.equal(calls.refresh, 1);
  assert.deepEqual(calls.toasts.at(-1), ["started drover/nightly", "g"]);
  assert.equal(state.jobRunning.has("drover/nightly"), true, "keeps running mark when refresh has not shown live lane yet");
  assert.equal(timers.size, 1, "schedules fallback timeout while waiting for live lane");

  // Second tap before live lane arrives must NOT send a duplicate POST
  await ctx.triggerJobRun("drover", "nightly", async () => {
    seen.push(["DUPLICATE"]);
    return { status: 202, ok: true, headers: { get: () => null } };
  });
  assert.equal(seen.length, 1, "blocks duplicate trigger while waiting for live lane");

  // Once refresh delivers the live lane, reconcileJobRunning clears the optimistic mark and cancels the timer
  state.lanes.push({ name: "drv-drover-job-nightly", state: "running" });
  assert.equal(ctx.reconcileJobRunning(), true);
  assert.equal(state.jobRunning.has("drover/nightly"), false, "clears optimistic mark once live lane appears");
  assert.equal(timers.size, 0, "cancels hold timer once live lane appears");
  assert.equal(pure.effectiveJobStatus(SAMPLE_JOBS_58[0], state.lanes, state.jobRunning).isRunning, true, "real live lane keeps job running");

  // If no live lane ever appears, the fallback timeout clears the running mark
  await ctx.triggerJobRun("drover", "speed-app", async () => ({ status: 202, ok: true, headers: { get: () => null } }));
  assert.equal(state.jobRunning.has("drover/speed-app"), true, "holds running mark for speed-app");
  flushTimers();
  assert.equal(state.jobRunning.has("drover/speed-app"), false, "timeout releases running mark when lane never appears");

  // 409 already running holds until live lane or timeout
  await ctx.triggerJobRun("drover", "speed-app", async () => ({ status: 409, ok: false, headers: { get: () => null } }));
  assert.deepEqual(calls.toasts.at(-1), ["drover/speed-app is already running", "a"]);
  assert.equal(state.jobRunning.has("drover/speed-app"), true, "409 keeps running mark until lane or timeout");
  flushTimers();
  assert.equal(state.jobRunning.has("drover/speed-app"), false);

  // 404 unsupported server clears immediately
  await ctx.triggerJobRun("drover", "speed-app", async () => ({ status: 404, ok: false, headers: { get: () => null } }));
  assert.deepEqual(calls.toasts.at(-1), ["single-job run not available on this drover server yet", "a"]);
  assert.equal(state.jobRunning.has("drover/speed-app"), false, "404 clears running mark immediately");

  // 500 failure clears immediately
  await ctx.triggerJobRun("drover", "speed-app", async () => ({ status: 500, ok: false, headers: { get: () => null }, json: async () => ({ error: "boom" }) }));
  assert.deepEqual(calls.toasts.at(-1), ["run speed-app failed: boom", "r"]);
  assert.equal(state.jobRunning.has("drover/speed-app"), false, "500 clears running mark immediately");
});

test("#58: triggerFleetOp sets inline busy spinner, calls exact ops endpoints, and toasts results", async () => {
  let busyDuringCall = false;
  const { ctx, state, main, calls } = jobsSandbox({
    api: async () => {
      busyDuringCall = state.opsBusy.has("housekeep") && main.innerHTML.includes('data-fleet-op="housekeep" aria-busy="true" disabled');
      return { pruned: 4 };
    },
  });
  await ctx.triggerFleetOp("housekeep");
  assert.equal(busyDuringCall, true, "fleet op button renders aria-busy spinner while running");
  assert.equal(state.opsBusy.has("housekeep"), false, "busy flag clears after completion");
  assert.deepEqual(JSON.parse(JSON.stringify(calls.api[0])), ["/api/v1/ops/housekeep", { method: "POST" }]);
  assert.deepEqual(calls.toasts.at(-1), ["housekeep: 4 pruned", "g"]);

  await ctx.triggerFleetOp("mirror");
  await ctx.triggerFleetOp("watch");
  await ctx.triggerFleetOp("run-due");
  assert.deepEqual(calls.api.slice(1).map((c) => c[0]), [
    "/api/v1/ops/mirror-sync",
    "/api/v1/ops/mirror-watch",
    "/api/v1/ops/jobs-run",
  ]);
});

// ---- #56: Structured Events drawer with Anvil PR/Diff/Issue links, inline PR summary & diff viewer, collapsed raw JSON ----
function eventDrawerSandbox(extra = {}) {
  const ctx = {
    state: {
      status: {
        repos: [
          { name: "anvil", provider: "anvil", slug: "anvil", web_url: "https://mini.tail.ts.net:3443/anvil" },
          { name: "drover-ui", provider: "anvil", slug: "drover-ui", web_url: "https://forge.example.com/drover-ui" },
        ],
        active_lanes: [],
      },
      lanes: [],
      queue: [],
      events: [],
      asks: [],
    },
    localStorage: { getItem: () => "" },
    location: { hostname: "mini.tail.ts.net" },
    showToast() {},
    renderAskCards() {},
    findAsk: () => null,
    openLaneTail() {},
    setTimeout: (fn) => { fn(); return 1; },
    ...extra,
  };
  vm.createContext(ctx);
  const code =
    slice(appSrc, "function esc(", "// --- pure:begin") +
    slice(appSrc, "// --- pure:begin", "// --- pure:end") +
    slice(appSrc, "function relAge(", "function dayBucket(") +
    slice(appSrc, "function anvilLink(", "function prInlineHtml(") +
    slice(appSrc, "const PILL_CLASS", "const holderLabel") +
    slice(appSrc, "function classifyEvent(", "function logbook(") +
    slice(appSrc, "function evStr(", "async function openLaneTail(");
  vm.runInContext(code, ctx);
  return ctx;
}

test("#56: anvilUiUrl builds PR, Diff (/files), and Issue URLs from repo web_url and anvil API URLs", () => {
  const web = "https://mini.tail.ts.net:3443/anvil";
  assert.equal(pure.anvilUiUrl("pulls", "anvil", 38, { url: web, provider: "anvil" }), "https://mini.tail.ts.net:3443/anvil/pulls/38");
  assert.equal(pure.anvilUiUrl("pulls", "anvil", 38, { url: web, provider: "anvil", sub: "files" }), "https://mini.tail.ts.net:3443/anvil/pulls/38/files");
  assert.equal(pure.anvilUiUrl("issues", "anvil", 37, { url: web, provider: "anvil" }), "https://mini.tail.ts.net:3443/anvil/issues/37");
  assert.equal(pure.anvilUiUrl("issues", "anvil", 37, { url: web, provider: "anvil", sub: "files" }), "https://mini.tail.ts.net:3443/anvil/issues/37", "files sub-path ignored for issues");

  const proxy = "https://forge.example.com/drover-ui/";
  assert.equal(pure.anvilUiUrl("pulls", "drover-ui", 56, { url: proxy, provider: "anvil" }), "https://forge.example.com/drover-ui/pulls/56");
  assert.equal(pure.anvilUiUrl("pulls", "drover-ui", 56, { url: proxy, provider: "anvil", sub: "files" }), "https://forge.example.com/drover-ui/pulls/56/files");
  assert.equal(pure.anvilUiUrl("issues", "drover-ui", 56, { url: proxy, provider: "anvil" }), "https://forge.example.com/drover-ui/issues/56");

  // drover.anvilUi base overrides Anvil repos, never external forges
  const override = "https://custom-anvil.example:3443/";
  assert.equal(pure.anvilUiUrl("pulls", "anvil", 38, { url: web, provider: "anvil", base: override, sub: "files" }), "https://custom-anvil.example:3443/anvil/pulls/38/files");
  assert.equal(pure.anvilUiUrl("pulls", "drover-ui", 56, { url: proxy, provider: "anvil", base: override }), "https://custom-anvil.example:3443/drover-ui/pulls/56");

  const apiUrl = "http://127.0.0.1:7781/api/v1/repos/drover-ui/pulls/14";
  assert.equal(pure.anvilUiUrl("pulls", "drover-ui", 14, { url: apiUrl, pageHost: "mini.tail.ts.net", sub: "files" }), "https://mini.tail.ts.net:3443/drover-ui/pulls/14/files");

  // GitHub: works with and without drover.anvilUi base set
  assert.equal(pure.anvilUiUrl("pulls", "r", 3, { url: "https://github.com/o/r", provider: "github", sub: "files" }), "https://github.com/o/r/pull/3/files");
  assert.equal(pure.anvilUiUrl("pulls", "r", 3, { url: "https://github.com/o/r", provider: "github", base: override }), "https://github.com/o/r/pull/3", "drover.anvilUi must not break GitHub PR links");
  assert.equal(pure.anvilUiUrl("pulls", "r", 3, { url: "https://github.com/o/r", provider: "github", base: override, sub: "files" }), "https://github.com/o/r/pull/3/files", "drover.anvilUi must not produce github.com/o/r/files");
  assert.equal(pure.anvilUiUrl("issues", "r", 3, { url: "https://github.com/o/r", provider: "github", base: override }), "https://github.com/o/r/issues/3");
  assert.equal(pure.anvilUiUrl("pulls", "r", 3, { url: "https://github.com/o/r/pull/3", provider: "github", base: override, sub: "files" }), "https://github.com/o/r/pull/3/files");
  assert.equal(pure.anvilUiUrl("pulls", "r", 3, { url: "https://github.com/o/r/pull/3/commits", provider: "github", sub: "files" }), "https://github.com/o/r/pull/3/files");

  // GitLab (gitlab.com, nested groups, self-hosted, and already-resolved MR/issue URLs)
  assert.equal(pure.anvilUiUrl("pulls", "r", 12, { url: "https://gitlab.com/o/r", provider: "gitlab" }), "https://gitlab.com/o/r/-/merge_requests/12");
  assert.equal(pure.anvilUiUrl("pulls", "r", 12, { url: "https://gitlab.com/o/r", provider: "gitlab", sub: "files" }), "https://gitlab.com/o/r/-/merge_requests/12/diffs");
  assert.equal(pure.anvilUiUrl("issues", "r", 12, { url: "https://gitlab.com/o/r", provider: "gitlab" }), "https://gitlab.com/o/r/-/issues/12");
  assert.equal(pure.anvilUiUrl("issues", "r", 12, { url: "https://gitlab.com/o/r", provider: "gitlab", sub: "files" }), "https://gitlab.com/o/r/-/issues/12", "diff suffix ignored for GitLab issues");
  assert.equal(pure.anvilUiUrl("pulls", "r", 12, { url: "https://gitlab.com/group/sub/repo/" }), "https://gitlab.com/group/sub/repo/-/merge_requests/12", "gitlab.com host detected even without provider");
  assert.equal(pure.anvilUiUrl("pulls", "r", 12, { url: "https://git.corp.internal/g/r", provider: "gitlab", base: override, sub: "files" }), "https://git.corp.internal/g/r/-/merge_requests/12/diffs", "self-hosted GitLab ignores drover.anvilUi");
  assert.equal(pure.anvilUiUrl("pulls", "r", 12, { url: "https://gitlab.com/o/r/-/merge_requests/12", base: override }), "https://gitlab.com/o/r/-/merge_requests/12");
  assert.equal(pure.anvilUiUrl("pulls", "r", 12, { url: "https://gitlab.com/o/r/-/merge_requests/12", base: override, sub: "files" }), "https://gitlab.com/o/r/-/merge_requests/12/diffs");
  assert.equal(pure.anvilUiUrl("pulls", "r", 12, { url: "https://gitlab.com/o/r/-/merge_requests/12/diffs", sub: "files" }), "https://gitlab.com/o/r/-/merge_requests/12/diffs");
  assert.equal(pure.anvilUiUrl("issues", "r", 12, { url: "https://gitlab.com/o/r/-/issues/12" }), "https://gitlab.com/o/r/-/issues/12");

  // Forgejo with drover.anvilUi base set
  assert.equal(pure.anvilUiUrl("pulls", "r", 7, { url: "https://codeberg.org/o/r", provider: "forgejo", base: override, sub: "files" }), "https://codeberg.org/o/r/pulls/7/files");
  assert.equal(pure.anvilUiUrl("pulls", "r", 3, { url: "javascript:alert(1)", sub: "files" }), "");

  // End-to-end Events drawer action bar for GitHub & GitLab repos while drover.anvilUi is set
  const ctx = eventDrawerSandbox({
    localStorage: { getItem: (k) => (k === "drover.anvilUi" ? override : "") },
  });
  ctx.state.status.repos.push(
    { name: "gh-repo", provider: "github", slug: "o/r", web_url: "https://github.com/o/r" },
    { name: "gl-repo", provider: "gitlab", slug: "g/r", web_url: "https://gitlab.com/g/r" },
  );
  const ghHtml = ctx.eventSheetHtml({ seq: 1, ts: 1797731515, kind: "merged", repo: "gh-repo", issue: 4, data: { pr: 9 } });
  assert.ok(ghHtml.includes('href="https://github.com/o/r/pull/9"'), "GitHub PR link intact when drover.anvilUi is set");
  assert.ok(ghHtml.includes('href="https://github.com/o/r/pull/9/files"'), "GitHub Diff link points to /pull/9/files when drover.anvilUi is set");
  assert.ok(ghHtml.includes('href="https://github.com/o/r/issues/4"'), "GitHub Issue link intact when drover.anvilUi is set");

  const glHtml = ctx.eventSheetHtml({ seq: 2, ts: 1797731515, kind: "merged", repo: "gl-repo", issue: 5, data: { pr: 11 } });
  assert.ok(glHtml.includes('href="https://gitlab.com/g/r/-/merge_requests/11"'), "GitLab PR link uses /-/merge_requests/11");
  assert.ok(glHtml.includes('href="https://gitlab.com/g/r/-/merge_requests/11/diffs"'), "GitLab Diff link uses /-/merge_requests/11/diffs");
  assert.ok(glHtml.includes('href="https://gitlab.com/g/r/-/issues/5"'), "GitLab Issue link uses /-/issues/5");
});

test("#56: eventDrawerKind, extractVerdict, and isActiveLane classify event payloads accurately", () => {
  for (const [kind, want] of [
    ["merged", "pr"],
    ["pr-opened", "pr"],
    ["pr-edit", "pr"],
    ["checks-pass", "checks-pass"],
    ["checks-fail", "error"],
    ["drive-error", "error"],
    ["update-failed", "error"],
    ["mirror-failed", "error"],
    ["verdict", "verdict"],
    ["review-verdict", "verdict"],
    ["review", "verdict"],
    ["review-requested", "other"],
    ["ask-opened", "ask"],
    ["ask-answered", "ask"],
    ["needs-decision", "ask"],
    ["lane-ended", "lane"],
    ["spawn-impl", "lane"],
    ["spawn-review", "lane"],
    ["spawn-fix", "lane"],
    ["queued", "other"],
    ["mirror-pushed", "other"],
  ]) {
    assert.equal(pure.eventDrawerKind(kind), want, `kind ${kind}`);
  }

  assert.deepEqual({ ...pure.extractVerdict({ verdict: "PASS" }) }, { label: "PASS", tone: "ok" });
  assert.deepEqual({ ...pure.extractVerdict({ verdict: "FAIL" }) }, { label: "FAIL", tone: "bad" });
  assert.deepEqual({ ...pure.extractVerdict({ body: "FAIL: missing test" }) }, { label: "FAIL", tone: "bad" });
  assert.deepEqual({ ...pure.extractVerdict({ tail: "reviewed commit\n\nVERDICT: PASS\nLooks good" }) }, { label: "PASS", tone: "ok" });
  assert.deepEqual({ ...pure.extractVerdict({ tail: "no decision" }) }, { label: "REVIEW", tone: "neutral" });

  assert.equal(pure.isActiveLane("drv-a-1-impl", [{ name: "drv-a-1-impl", state: "running" }]), true);
  assert.equal(pure.isActiveLane("drv-a-1-impl", [{ name: "drv-a-1-impl", state: "exited" }]), false);
  assert.equal(pure.isActiveLane("drv-a-1-impl", [], [{ name: "drv-a-1-impl", state: "working" }]), true);
  assert.equal(pure.isActiveLane("drv-missing", [{ name: "drv-a-1-impl", state: "running" }]), false);
});

test("#56: mdHtml and diffHtml render formatted markdown and syntax-tinted unified diffs with full XSS escaping", () => {
  const ctx = eventDrawerSandbox();
  const evil = "<img src=x onerror=alert(1)>";
  const md = ctx.mdHtml(`## Summary\n- Fixed **bug** in \`app.js\`\n- See [Anvil](https://mini:3443/anvil) and [bad](javascript:alert(1))\n> quote ${evil}\n---\n\`\`\`js\nconst x = 1;\n\`\`\``);
  assert.ok(md.includes('<p class="lt-h h2">Summary</p>'));
  assert.ok(md.includes("<b>bug</b>"));
  assert.ok(md.includes("<code>app.js</code>"));
  assert.ok(md.includes('<a class="lnk" href="https://mini:3443/anvil" target="_blank" rel="noopener">Anvil</a>'));
  assert.ok(!md.includes('href="javascript:'), "javascript: links must never render as anchors");
  assert.ok(!md.includes("<img"), "HTML tags must be escaped");
  assert.ok(md.includes('<hr class="ev-hr">'));
  assert.ok(md.includes('<pre class="lt-code" data-lang="js">'));

  const diffSample = [
    "diff --git a/src/a.js b/src/a.js",
    "index 111..222 100644",
    "--- a/src/a.js",
    "+++ b/src/a.js",
    "@@ -1,2 +1,3 @@",
    " const a = 1;",
    "-const b = 2;",
    `+const b = "${evil}";`,
    "+const c = 3;",
  ].join("\n");
  const diff = ctx.diffHtml(diffSample);
  assert.ok(diff.includes("<span>1 file</span>"));
  assert.ok(diff.includes('<span class="df-stat-add">+2</span>'));
  assert.ok(diff.includes('<span class="df-stat-del">-1</span>'));
  assert.ok(diff.includes('class="df-l df-file"'));
  assert.ok(diff.includes('class="df-l df-meta"'));
  assert.ok(diff.includes('class="df-l df-hunk"'));
  assert.ok(diff.includes('class="df-l df-add"'));
  assert.ok(diff.includes('class="df-l df-del"'));
  assert.ok(diff.includes('class="df-l df-ctx"'));
  assert.ok(!diff.includes("<img"), "diff lines must be escaped");

  const capped = ctx.diffHtml("+a\n+b\n+c\n+d", { maxLines: 2 });
  assert.ok(capped.includes("… 2 more lines"), "truncates huge diffs with a footer note");
  assert.equal(ctx.diffHtml("   "), '<p class="m">(empty diff)</p>');
});

test("#56: merged / pr-opened / pr-edit events render Anvil links, copyable SHA, merge metadata, lazy PR host & diff fold, and collapsed raw JSON", () => {
  const ctx = eventDrawerSandbox();
  const merged = {
    seq: 100,
    ts: 1797731515,
    kind: "merged",
    repo: "anvil",
    issue: 37,
    actor: "kick",
    data: {
      pr: 38,
      integration: "staging",
      branch: "drover/issue-37",
      head_sha: "68e977433d533ae9aa0f6f0cfeb8d78dba7cad2a",
    },
  };
  const html = ctx.eventSheetHtml(merged);
  assert.ok(html.includes('href="https://mini.tail.ts.net:3443/anvil/pulls/38"'), "Open PR link uses repo web_url");
  assert.ok(html.includes("<span>Open PR #38 ↗</span>"));
  assert.ok(html.includes('href="https://mini.tail.ts.net:3443/anvil/pulls/38/files"'), "Diff link points to /pulls/<N>/files");
  assert.ok(html.includes("<span>Diff ↗</span>"));
  assert.ok(html.includes('href="https://mini.tail.ts.net:3443/anvil/issues/37"'), "Issue link points to /issues/<N>");
  assert.ok(html.includes("<span>Issue #37 ↗</span>"));
  assert.ok(html.includes('data-copy-sha="68e977433d533ae9aa0f6f0cfeb8d78dba7cad2a"'));
  assert.ok(html.includes(">68e9774</span>"), "SHA badge shows 7 chars");
  assert.ok(html.includes("drover/issue-37 → staging"), "structured branch -> target summary");
  assert.ok(html.includes('data-ev-pr-host="38"'), "lazy PR summary placeholder present");
  assert.match(html, /<details class="ev-fold ev-diff-fold" data-ev-diff="38">/, "view diff starts collapsed");
  assert.ok(!/<details[^>]*data-ev-diff[^>]*\bopen\b/.test(html), "diff viewer must not be open by default");
  assert.match(html, /<details class="ev-fold ev-raw" data-raw-json>/, "raw json starts collapsed");
  assert.ok(!/<details[^>]*data-raw-json[^>]*\bopen\b/.test(html), "raw json must not be open by default");

  // pr-edit with boolean title: false must not print "false" as title
  const editHtml = ctx.eventSheetHtml({
    seq: 101, ts: 1797731271, kind: "pr-edit", repo: "drover-ui", issue: 56, actor: "cli",
    data: { pr: 57, title: false, body: true },
  });
  assert.ok(!editHtml.includes("<p class=\"ev-title\">"), "boolean title flag is not treated as title string");
  assert.ok(editHtml.includes("body"), "edited field flag shown in summary");
});

test("#56: checks-fail / drive-error / update-failed / mirror-failed render error banner and readable unescaped multiline logs", () => {
  const ctx = eventDrawerSandbox();
  const checksFail = {
    seq: 200, ts: 1797731000, kind: "checks-fail", repo: "anvil", issue: 12, actor: "daemon",
    data: {
      pr: 15,
      head_sha: "7da606047f4e1b77c8dd6ba3388e01fa6aa94dca",
      tail: "ok    core/docs      0.1s / 10s\nFAIL  rust/clippy   15.1s / 600s\n      error: unused variable `x`",
    },
  };
  const cfHtml = ctx.eventSheetHtml(checksFail);
  assert.ok(cfHtml.includes('data-ev-error-banner'), "error banner present");
  assert.ok(cfHtml.includes("checks failed: rust/clippy"), "banner names failed gate");
  assert.ok(cfHtml.includes('data-gate="fail"'), "failed gate pill rendered");
  const logMatch = cfHtml.match(/<pre class="ev-log" data-ev-log>([\s\S]*?)<\/pre>/);
  assert.ok(logMatch, "visible scrollable log tail rendered");
  assert.ok(logMatch[1].includes("ok    core/docs      0.1s / 10s\nFAIL  rust/clippy"), "newlines preserved cleanly, not escaped \\n");
  assert.ok(!logMatch[1].includes("\\n"), "log block does not show JSON-escaped \\n");
  assert.ok(!/<details[^>]*data-raw-json[^>]*\bopen\b/.test(cfHtml), "raw json collapsed");

  const driveErr = {
    seq: 201, ts: 1797731165, kind: "drive-error", repo: "anvil", issue: null, actor: "daemon",
    data: { error: "spawning lane failed\nline two: ACCOUNT_SETUP\nline three: <script>x</script>" },
  };
  const deHtml = ctx.eventSheetHtml(driveErr);
  assert.ok(deHtml.includes("spawning lane failed"), "first line in error banner");
  const deLog = deHtml.match(/<pre class="ev-log" data-ev-log>([\s\S]*?)<\/pre>/);
  assert.ok(deLog && deLog[1].includes("spawning lane failed\nline two: ACCOUNT_SETUP"), "multiline error preserves real newlines");
  assert.ok(!deHtml.includes("<script>x</script>"), "error text is XSS-escaped");
});

test("#56: verdict, ask, lane, and fallback events each render structured views with collapsed raw JSON", () => {
  const ctx = eventDrawerSandbox();

  // Verdict PASS & FAIL
  const vFail = ctx.eventSheetHtml({
    seq: 300, ts: 1797731000, kind: "review-verdict", repo: "anvil", issue: 7, actor: "kick",
    data: { verdict: "FAIL", head_sha: "5d0859d5df870e4dea628b7988b72a914cc5a820", tail: "## Findings\n- Fix `db.rs:42`\n\nVERDICT: FAIL" },
  });
  assert.ok(vFail.includes('class="ev-verdict bad" data-ev-verdict="fail">FAIL</span>'));
  assert.ok(vFail.includes("<code>db.rs:42</code>"));

  const vPass = ctx.eventSheetHtml({
    seq: 301, ts: 1797731001, kind: "verdict", repo: "anvil", issue: 7, actor: "kick",
    data: { body: "PASS\n\nAll tests verified." },
  });
  assert.ok(vPass.includes('class="ev-verdict ok" data-ev-verdict="pass">PASS</span>'));

  // Ask opened & answered
  const askOpen = ctx.eventSheetHtml({
    seq: 302, ts: 1797731002, kind: "ask-opened", repo: "anvil", issue: 9, actor: "cli",
    data: { id: "q42", kind: "owner", question: "Pick **one** strategy?", options: ["Option A", "Option B"] },
  });
  assert.ok(askOpen.includes("data-ev-question"));
  assert.ok(askOpen.includes("<b>one</b>"));
  assert.ok(askOpen.includes("<ol class=\"ev-opts\"><li>Option A</li><li>Option B</li></ol>"));

  const askAns = ctx.eventSheetHtml({
    seq: 303, ts: 1797731003, kind: "ask-answered", repo: "anvil", issue: 9, actor: "guy",
    data: { id: "q42", answer: "Use Option A" },
  });
  assert.ok(askAns.includes('data-ev-answer'));
  assert.ok(askAns.includes("answered by <b>guy</b>"));
  assert.ok(askAns.includes("Use Option A"));

  // Lane ended: active lane gets jump button; inactive lane omits it
  const laneActive = ctx.eventSheetHtml({
    seq: 304, ts: 1797731004, kind: "spawn-fix", repo: "anvil", issue: 9, actor: "daemon",
    data: { lane: "drv-anvil-9-fix", pr: 11, round: 2, reason: "checks failed", tail: "[tool] cargo test (completed)\ndone" },
  }, { activeLanes: [{ name: "drv-anvil-9-fix", state: "running" }] });
  assert.ok(laneActive.includes('data-jump-lane="drv-anvil-9-fix"'), "active lane shows 1-tap jump to lane log");
  assert.ok(laneActive.includes("<dt>role</dt><dd>fix</dd>"));
  assert.ok(laneActive.includes("<dt>round</dt><dd>2</dd>"));
  assert.ok(laneActive.includes("data-ev-lane-tail"));

  const laneInactive = ctx.eventSheetHtml({
    seq: 305, ts: 1797731005, kind: "lane-ended", repo: "anvil", issue: 9, actor: "kick",
    data: { lane: "drv-anvil-9-impl", stage: "impl", has_open_pr: true },
  }, { activeLanes: [{ name: "drv-anvil-9-impl", state: "exited" }] });
  assert.ok(!laneInactive.includes("data-jump-lane"), "inactive lane does not show active jump button");
  assert.ok(laneInactive.includes("<dt>open pr</dt><dd><span class=\"lbl\">yes</span></dd>"));

  // Fallback KV table
  const fallback = ctx.eventSheetHtml({
    seq: 306, ts: 1797731006, kind: "queued", repo: "drover-ui", issue: 56, actor: "cli",
    data: { position: 240, title: "Structured events drawer", docs_url: "https://example.com/spec" },
  });
  assert.ok(fallback.includes('data-ev-view="other"'));
  assert.ok(fallback.includes("<dt>position</dt><dd>240</dd>"));
  assert.ok(fallback.includes('href="https://example.com/spec"'));
  assert.ok(!/<details[^>]*data-raw-json[^>]*\bopen\b/.test(fallback));
});

test("#56: openEventSheet lazily fetches PR summary, lazily loads diff on toggle, copies SHA, and jumps to active lane log", async () => {
  const apiCalls = [];
  const diffCalls = [];
  const copied = [];
  const toasts = [];
  const jumped = [];
  let opened = null;

  const shaListeners = {};
  const shaClasses = new Set();
  const shaBtn = {
    dataset: { copySha: "68e977433d533ae9aa0f6f0cfeb8d78dba7cad2a" },
    classList: { add: (c) => shaClasses.add(c), remove: (c) => shaClasses.delete(c) },
    addEventListener: (k, f) => { shaListeners[k] = f; },
  };
  const prHost = { dataset: { evPrHost: "38" }, isConnected: true, innerHTML: "" };
  const branchEl = { textContent: "into staging" };
  const diffHost = { isConnected: true, innerHTML: "" };
  const diffListeners = {};
  const diffFold = {
    dataset: { evDiff: "38" },
    open: false,
    querySelector: (sel) => (sel === "[data-ev-diff-host]" ? diffHost : null),
    addEventListener: (k, f) => { diffListeners[k] = f; },
  };
  const jumpListeners = {};
  const jumpBtn = { dataset: { jumpLane: "drv-anvil-37-impl" }, addEventListener: (k, f) => { jumpListeners[k] = f; } };

  const root = {
    querySelectorAll: (sel) => (sel === "[data-copy-sha]" ? [shaBtn] : []),
    querySelector: (sel) => ({
      "[data-ev-pr-host]": prHost,
      "[data-ev-branch]": branchEl,
      "[data-ev-diff]": diffFold,
      "[data-jump-lane]": jumpBtn,
    }[sel] || null),
  };

  const ctx = eventDrawerSandbox({
    openSheet: (title, html, bind) => { opened = { title, html }; bind?.(root); },
    showToast: (m, t) => toasts.push([m, t]),
    copyText: async (txt) => { copied.push(txt); return true; },
    openLaneTail: (name) => jumped.push(name),
    api: async (p) => {
      apiCalls.push(p);
      // Mirror Drover's /prs endpoint: merged PRs are only returned with ?open=false.
      if (!p.includes("open=false")) return [];
      return [{ number: 38, state: "merged", title: "Add migration helper", head_branch: "drover/issue-37", base_branch: "staging", body: "Fixes #37\n- **clean** diff" }];
    },
    fetchPrDiff: async (repo, num) => {
      diffCalls.push([repo, num]);
      return "diff --git a/x.rs b/x.rs\n@@ -1 +1 @@\n-old\n+new";
    },
  });

  ctx.openEventSheet({
    seq: 400, ts: 1797731515, kind: "merged", repo: "anvil", issue: 37, actor: "kick",
    data: { pr: 38, integration: "staging", head_sha: "68e977433d533ae9aa0f6f0cfeb8d78dba7cad2a" },
  });
  await new Promise((r) => setImmediate(r));

  assert.ok(opened, "sheet opened");
  assert.deepEqual(apiCalls, ["/api/v1/repos/anvil/prs?open=false"], "PR list fetched lazily with ?open=false so merged PRs are included");
  assert.ok(prHost.innerHTML.includes('data-ev-pr-state>merged</span>'), "merged PR state rendered inline");
  assert.ok(prHost.innerHTML.includes("Add migration helper"), "PR title rendered inline");
  assert.ok(prHost.innerHTML.includes("<b>clean</b> diff"), "PR markdown body rendered inline");
  assert.equal(branchEl.textContent, "drover/issue-37 → staging", "branch arrow upgraded from PR metadata");
  assert.deepEqual(diffCalls, [], "diff NOT fetched while [view diff] is collapsed");

  // Expanding [view diff ▸] triggers lazy diff fetch once
  diffFold.open = true;
  await diffListeners.toggle();
  assert.deepEqual(diffCalls, [["anvil", 38]], "diff fetched on first expand");
  assert.ok(diffHost.innerHTML.includes('class="df-l df-add">+new</div>'));
  assert.ok(diffHost.innerHTML.includes('class="df-l df-del">-old</div>'));

  // Re-toggling does not re-fetch once loaded
  await diffListeners.toggle();
  assert.equal(diffCalls.length, 1, "cached diff is not fetched twice");

  // Clicking SHA copies full 40-char SHA and toasts
  await shaListeners.click();
  assert.deepEqual(copied, ["68e977433d533ae9aa0f6f0cfeb8d78dba7cad2a"]);
  assert.deepEqual(toasts.at(-1), ["copied 68e9774", "g"]);

  // Clicking jump-to-lane calls openLaneTail
  jumpListeners.click();
  assert.deepEqual(jumped, ["drv-anvil-37-impl"]);
});

test("#56: copyText falls back cleanly, cleans up textarea, and openEventSheet shows copy failed when copyText returns false", async () => {
  // Test real copyText implementation directly in a VM sandbox
  const makeCopyCtx = (navigatorObj, documentObj) => {
    const c = { navigator: navigatorObj, document: documentObj };
    vm.createContext(c);
    vm.runInContext(slice(appSrc, "async function copyText(", "async function applyScheme("), c);
    return c;
  };

  // 1) navigator.clipboard.writeText succeeds
  const written = [];
  const c1 = makeCopyCtx({ clipboard: { writeText: async (t) => { written.push(t); } } }, undefined);
  assert.equal(await c1.copyText("abc1234"), true);
  assert.deepEqual(written, ["abc1234"]);

  // 2) clipboard rejects -> falls back to textarea + execCommand('copy') returning false -> returns false and removes textarea
  let appended = 0;
  let removed = 0;
  let selected = false;
  const makeDoc = (execImpl) => ({
    body: { appendChild: () => { appended++; } },
    createElement: () => ({
      value: "",
      style: {},
      setAttribute() {},
      select() { selected = true; },
      remove() { removed++; },
    }),
    execCommand: execImpl,
  });
  const c2 = makeCopyCtx(
    { clipboard: { writeText: async () => { throw new Error("NotAllowedError"); } } },
    makeDoc(() => false),
  );
  assert.equal(await c2.copyText("deadbeef"), false, "false execCommand must return false");
  assert.equal(selected, true);
  assert.equal(appended, 1);
  assert.equal(removed, 1, "temporary textarea must be removed");

  // 3) execCommand throws -> still removes textarea and returns false
  appended = 0;
  removed = 0;
  const c3 = makeCopyCtx(undefined, makeDoc(() => { throw new Error("blocked"); }));
  assert.equal(await c3.copyText("deadbeef"), false);
  assert.equal(appended, 1);
  assert.equal(removed, 1, "textarea removed even when execCommand throws");

  // 4) execCommand returns true -> succeeds
  const c4 = makeCopyCtx(undefined, makeDoc(() => true));
  assert.equal(await c4.copyText("deadbeef"), true);

  // 5) openEventSheet must NOT show green "copied" toast or add .ok when copyText returns false
  const toasts = [];
  const shaClasses = new Set();
  const shaListeners = {};
  const shaBtn = {
    dataset: { copySha: "68e977433d533ae9aa0f6f0cfeb8d78dba7cad2a" },
    classList: { add: (c) => shaClasses.add(c), remove: (c) => shaClasses.delete(c) },
    addEventListener: (k, f) => { shaListeners[k] = f; },
  };
  const root = {
    querySelectorAll: (sel) => (sel === "[data-copy-sha]" ? [shaBtn] : []),
    querySelector: () => null,
  };
  const ctx = eventDrawerSandbox({
    openSheet: (_title, _html, bind) => { bind?.(root); },
    showToast: (m, t) => toasts.push([m, t]),
    copyText: async () => false,
    api: async () => [],
  });
  ctx.openEventSheet({
    seq: 410, ts: 1797731515, kind: "checks-fail", repo: "anvil", issue: 37, actor: "daemon",
    data: { pr: 38, head_sha: "68e977433d533ae9aa0f6f0cfeb8d78dba7cad2a", tail: "FAIL test" },
  });
  await shaListeners.click();
  assert.deepEqual(toasts, [["copy failed", "r"]], "false copyText must toast red 'copy failed', never green 'copied'");
  assert.equal(shaClasses.has("ok"), false, "failed copy must not add .ok class");
});

test("#56: openEventSheet guards non-drawer ask events and stale ask-answered without null-DOM crash", async () => {
  const renderAskCalls = [];
  const copied = [];
  const toasts = [];
  const shaListeners = {};
  const shaBtn = {
    dataset: { copySha: "abcdef1234567890abcdef1234567890abcdef12" },
    classList: { add() {}, remove() {} },
    addEventListener: (k, f) => { shaListeners[k] = f; },
  };
  const root = {
    querySelectorAll: (sel) => (sel === "[data-copy-sha]" ? [shaBtn] : []),
    querySelector: () => null, // simulates no [data-ask-sheet] rendered
  };
  let openedHtml = "";
  const ctx = eventDrawerSandbox({
    openSheet: (_title, html, bind) => { openedHtml = html; bind?.(root); },
    findAsk: (id) => ({ id, question: "Still open?" }),
    renderAskCards: (host, asks) => {
      if (!host) throw new TypeError("Cannot read properties of null (reading 'dataset')");
      renderAskCalls.push([host, asks]);
    },
    copyText: async (s) => { copied.push(s); return true; },
    showToast: (m, t) => toasts.push([m, t]),
  });

  // ask-failed is classified as 'asks' by classifyEvent but rendered as 'error' by eventDrawerKind
  assert.doesNotThrow(() => {
    ctx.openEventSheet({
      seq: 420, ts: 1797731515, kind: "ask-failed", repo: "anvil", issue: 9, actor: "daemon",
      data: { id: "q42", error: "notification failed", head_sha: "abcdef1234567890abcdef1234567890abcdef12" },
    });
  }, "ask-failed with open ask id must not crash on missing [data-ask-sheet]");
  assert.equal(renderAskCalls.length, 0);
  await shaListeners.click();
  assert.deepEqual(copied, ["abcdef1234567890abcdef1234567890abcdef12"], "subsequent SHA copy handler still bound");
  assert.deepEqual(toasts.at(-1), ["copied abcdef1", "g"]);

  // ask-answered with stale open ask in findAsk must still render answered view, including numeric choice 0
  ctx.openEventSheet({
    seq: 421, ts: 1797731516, kind: "ask-answered", repo: "anvil", issue: 9, actor: "guy",
    data: { id: "q42", choice: 0 },
  });
  assert.ok(openedHtml.includes("data-ev-answer"), "ask-answered renders answered summary even if findAsk is stale");
  assert.ok(openedHtml.includes("<p>0</p>"), "numeric choice 0 is preserved");
  assert.equal(renderAskCalls.length, 0);
});

test("#56: evActionsHtml ignores non-PR d.url and anvilUiUrl handles cross-kind item URLs, dead lanes, hunk diffs, and update-conflict files", () => {
  // Cross-kind and mismatched-number item URLs in anvilUiUrl
  assert.equal(pure.anvilUiUrl("pulls", "r", 9, { url: "https://github.com/o/r/issues/4", provider: "github" }), "https://github.com/o/r/pull/9");
  assert.equal(pure.anvilUiUrl("pulls", "r", 9, { url: "https://github.com/o/r/issues/4", provider: "github", sub: "files" }), "https://github.com/o/r/pull/9/files");
  assert.equal(pure.anvilUiUrl("pulls", "r", 9, { url: "https://github.com/o/r/pull/3", provider: "github" }), "https://github.com/o/r/pull/9");
  assert.equal(pure.anvilUiUrl("issues", "r", 37, { url: "https://forge.example.com/drover-ui/pulls/38", provider: "anvil" }), "https://forge.example.com/drover-ui/issues/37");
  assert.equal(pure.anvilUiUrl("pulls", "r", 15, { url: "https://gitlab.com/o/r/-/issues/12", provider: "gitlab", sub: "files" }), "https://gitlab.com/o/r/-/merge_requests/15/diffs");
  assert.equal(pure.anvilUiUrl("pulls", "r", 7, { url: "https://gitlab.internal/o/r", provider: "forgejo", sub: "files" }), "https://gitlab.internal/o/r/pulls/7/files", "explicit forgejo provider wins over gitlab.* host heuristic");

  // Non-PR d.url (e.g. GitHub Actions run URL on checks-fail) must not corrupt Open PR / Diff links
  const ctx = eventDrawerSandbox();
  ctx.state.status.repos.push({ name: "gh-repo", provider: "github", slug: "o/r", web_url: "https://github.com/o/r" });
  const ciFailHtml = ctx.eventSheetHtml({
    seq: 430, ts: 1797731515, kind: "checks-fail", repo: "gh-repo", issue: 4, actor: "daemon",
    data: { pr: 9, url: "https://github.com/o/r/actions/runs/999", tail: "FAIL core/lint" },
  });
  assert.ok(ciFailHtml.includes('href="https://github.com/o/r/pull/9"'), "Open PR link ignores CI run d.url");
  assert.ok(ciFailHtml.includes('href="https://github.com/o/r/pull/9/files"'), "Diff link ignores CI run d.url");

  // Dead / failed / exited lanes are NOT active
  assert.equal(pure.isActiveLane("l1", [{ name: "l1", state: "failed" }]), false);
  assert.equal(pure.isActiveLane("l1", [{ name: "l1", state: "crashed" }]), false);
  assert.equal(pure.isActiveLane("l1", [{ name: "l1", state: "errored" }]), false);
  assert.equal(pure.isActiveLane("l1", [{ name: "l1", state: "working", exit: 0 }]), false);
  assert.equal(pure.isActiveLane("l1", [{ name: "l1", state: "running", exit: null }]), true);

  // extractVerdict prefers the final VERDICT line over an earlier mention
  assert.deepEqual(
    { ...pure.extractVerdict({ tail: "Respond with VERDICT: PASS or VERDICT: FAIL.\n\nFound a bug.\nVERDICT: FAIL" }) },
    { label: "FAIL", tone: "bad" },
  );

  // diffHtml counts and highlights deleted --- / added +++ lines inside hunks
  const hunkDiff = ctx.diffHtml([
    "diff --git a/doc.md b/doc.md",
    "--- a/doc.md",
    "+++ b/doc.md",
    "@@ -1,2 +1,2 @@",
    "----",
    "--- sql comment",
    "+++counter;",
  ].join("\n"));
  assert.ok(hunkDiff.includes('<span class="df-stat-add">+1</span>'), "+++counter counted as addition");
  assert.ok(hunkDiff.includes('<span class="df-stat-del">-2</span>'), "---- and --- comment counted as deletions");
  assert.ok(hunkDiff.includes('class="df-l df-del">----</div>'));
  assert.ok(hunkDiff.includes('class="df-l df-del">--- sql comment</div>'));
  assert.ok(hunkDiff.includes('class="df-l df-add">+++counter;</div>'));

  // update-conflict displays conflicting files in structured drawer; pure-digit timestamps are not truncated as SHAs
  const conflictHtml = ctx.eventSheetHtml({
    seq: 431, ts: 1797731515, kind: "update-conflict", repo: "drover-ui", issue: 56, actor: "daemon",
    data: { pr: 57, files: ["dist/app.js", "web/src/app.js"], head_sha: "c145ee9a5ddd339dbc108b8470467f76f6034a9c" },
  });
  assert.ok(conflictHtml.includes("update conflict (2 files)"), "conflict headline includes file count");
  assert.ok(conflictHtml.includes("dist/app.js, web/src/app.js"), "conflicting files rendered in KV");

  const tsVal = ctx.evValHtml("1797731515000");
  assert.ok(!tsVal.includes("data-copy-sha"), "pure-digit timestamp is not truncated into a SHA button");
  assert.equal(tsVal, "1797731515000");

  // prSummaryHtml avoids duplicating identical title and body already rendered from event payload
  const deduped = ctx.prSummaryHtml(
    { state: "open", title: "Same title", body: "Same body", head_branch: "a", base_branch: "b" },
    { hadBody: true, eventTitle: "Same title", eventBody: "Same body" },
  );
  assert.ok(!deduped.includes("Same title"), "identical PR title not duplicated");
  assert.ok(!deduped.includes("Same body"), "identical PR body not duplicated");
});

test("#56: index.html includes 390px-safe Events drawer CSS and bumps app.js cache buster", () => {
  const html = fs.readFileSync(path.join(process.cwd(), "dist/index.html"), "utf8");
  assert.match(html, /#sheet>\.sp\{[^}]*box-sizing:border-box;max-width:100%;overflow-x:hidden/);
  assert.match(html, /\.ev-act\{[^}]*flex-wrap:wrap/);
  assert.match(html, /\.ev-sha-inline::after\{[^}]*padding-right:var\(--s1\)/);
  assert.match(html, /\.ev-kv dt\{[^}]*overflow-wrap:anywhere/);
  assert.match(html, /\.ev-log\{[^}]*max-width:100%[^}]*overflow:auto/);
  assert.match(html, /\.ev-diff-code\{[^}]*max-width:100%[^}]*overflow:auto/);
  assert.match(html, /\.df-add\{[^}]*var\(--g\)/);
  assert.match(html, /\.df-del\{[^}]*var\(--r\)/);
  assert.match(html, /\.df-hunk\{[^}]*var\(--c\)/);
  const m = html.match(/\/app\.js\?v=(\d+)/);
  assert.ok(m && Number(m[1]) >= 25, `app.js cache buster bumped (got ${m?.[0]})`);
});

const NOW64 = 1797753600;
const DUAL_WINDOW_STATUS = {
  accounts: [
    {
      provider: "antigravity-acp",
      active: "acct-a",
      accounts: [{
        name: "acct-a",
        state: "signed_in",
        runs: 3,
        used_pct: 19,
        resets_at: NOW64 + 2 * 3600 + 30 * 60,
        windows: [
          { id: "5h", used_pct: 19, resets_at: NOW64 + 2 * 3600 + 30 * 60 },
          { id: "7d", used_pct: 5, resets_at: NOW64 + 5 * 86400 + 4 * 3600 },
        ],
      }],
    },
    {
      provider: "claude",
      active: "acct-b",
      accounts: [{
        name: "acct-b",
        state: "signed_in",
        runs: 6,
        used_pct: 95,
        windows: [
          { id: "7d", used_pct: 40, resets_at: NOW64 + 4 * 86400 },
          { id: "5h", used_pct: 95, resets_at: NOW64 + 90 * 60 },
        ],
      }],
    },
    {
      provider: "codex",
      active: "acct-c",
      accounts: [{
        name: "acct-c",
        state: "signed_in",
        runs: 1,
        windows: [
          { id: "5h", used_pct: 10, resets_at: NOW64 + 3 * 3600 },
          { id: "7d", used_pct: 88, resets_at: NOW64 + 2 * 86400 + 6 * 3600 },
        ],
      }],
    },
  ],
};

test("#64: tightest (binding) window drives leftPct and one-line compact strip across 5h + 7d payloads", () => {
  const groups = pure.shedAccountGroups(DUAL_WINDOW_STATUS);
  assert.deepEqual(
    groups.map((g) => `${g.short}:${g.lead.leftPct}:7d=${g.lead.used7d}:wins=${g.lead.windows.map((w) => w.id).join(",")}`),
    [
      "agy:81:7d=5:wins=5h,7d",
      "claude:5:7d=40:wins=5h,7d",
      "codex:12:7d=88:wins=5h,7d",
    ],
    "5h precedes 7d canonically and leftPct always reflects the tightest window",
  );

  // Compact top strip stays one line with binding % left per provider
  const { g } = sheetSandbox();
  const strip = g.hostStripHtml(DUAL_WINDOW_STATUS);
  assert.ok(!strip.includes("\n"), "compact strip remains a single line");
  assert.match(strip, /class="g" data-strip-provider="agy" data-strip-left="81">agy 81%</);
  assert.match(strip, /class="r" data-strip-provider="claude" data-strip-left="5">claude 5%</);
  assert.match(strip, /class="r" data-strip-provider="codex" data-strip-left="12">codex 12%</);

  // Nested usage.windows fallback when top-level windows is empty, left_pct support, and blank string safety
  const alt = pure.shedAccounts({
    accounts: [{
      provider: "claude",
      name: "acct-alt",
      state: "signed_in",
      used_pct: "",
      windows: [],
      usage: {
        windows: [
          { id: "7d-sonnet", left_pct: "72%", resets_at: NOW64 + 3 * 86400 },
          { id: "5h", left_pct: 18, resets_at: NOW64 + 2 * 3600 },
        ],
      },
    }],
  })[0];
  assert.equal(alt.leftPct, 18);
  assert.deepEqual(alt.windows.map((w) => [w.id, w.leftPct, w.durationSecs]), [
    ["5h", 18, 5 * 3600],
    ["7d-sonnet", 72, 7 * 86400],
  ]);
});

test("#64: Limits & Barn sheet renders stacked 5h and 7d quota bars with reset timers, pace ticks, and binding markers", () => {
  const { g } = sheetSandbox();
  const html = g.hostSheetHtml(DUAL_WINDOW_STATUS, NOW64);
  const card = (p) => html.split(`data-lim-provider="${p}"`)[1].split("</section>")[0];

  // Antigravity: 5h (81% left, binding, pace 50%) stacked above 7d (95% left, pace 74%)
  const agy = card("agy");
  assert.match(agy, /data-lim-summary="81">81% left</);
  assert.ok(agy.includes("data-lim-wins"), "dual-window account uses stacked .lim-wins container");
  assert.ok(agy.indexOf('data-lim-win="5h"') < agy.indexOf('data-lim-win="7d"'), "5h stacked above 7d");
  assert.match(agy, /data-lim-win="5h" data-lim-binding[\s\S]*resets in 2h 30m[\s\S]*data-win-left="81">81% left<[\s\S]*class="lim-fill g" style="width:81%"[\s\S]*data-lim-pace="50"/);
  assert.match(agy, /data-lim-win="7d">[\s\S]*resets in 5d 4h[\s\S]*data-win-left="95">95% left<[\s\S]*class="lim-fill g" style="width:95%"[\s\S]*data-lim-pace="74"/);

  // Claude: API sent [7d, 5h] reversed; UI still stacks 5h (5% red, binding) above 7d (60% green)
  const claude = card("claude");
  assert.match(claude, /data-lim-summary="5">5% left</);
  assert.ok(claude.indexOf('data-lim-win="5h"') < claude.indexOf('data-lim-win="7d"'), "reversed [7d, 5h] normalized to 5h above 7d");
  assert.match(claude, /data-lim-win="5h" data-lim-binding[\s\S]*resets in 1h 30m[\s\S]*class="lim-val r" data-win-left="5">5% left<[\s\S]*class="lim-fill r" style="width:5%"/);
  assert.match(claude, /data-lim-win="7d">[\s\S]*resets in 4d[\s\S]*class="lim-val g" data-win-left="60">60% left<[\s\S]*class="lim-fill g" style="width:60%"/);

  // Codex: 7d is tighter (12% red, binding) while 5h has 90% green
  const codex = card("codex");
  assert.match(codex, /data-lim-summary="12">12% left</);
  assert.match(codex, /data-lim-win="5h">[\s\S]*resets in 3h[\s\S]*class="lim-val g" data-win-left="90">90% left</);
  assert.match(codex, /data-lim-win="7d" data-lim-binding[\s\S]*resets in 2d 6h[\s\S]*class="lim-val r" data-win-left="12">12% left</);

  // Tied windows omit data-lim-binding; extraState, n/a window and XSS payloads render safely
  const edge = g.hostSheetHtml({
    accounts: [{
      provider: "claude",
      active: "acct-edge",
      accounts: [{
        name: "acct-edge",
        state: "cooling",
        windows: [
          { id: "5h", used_pct: 20, resets_at: NOW64 + 3600 },
          { id: "7d", used_pct: 20, resets_at: NOW64 + 86400 },
          { id: "<bad>", resets_at: NOW64 + 1800 },
        ],
      }],
    }],
  }, NOW64);
  assert.ok(!edge.includes("data-lim-binding"), "tied windows do not mark a single binding window");
  assert.ok(!edge.includes("<bad>"), "window id escaped");
  assert.match(edge, /data-lim-win="&lt;bad&gt;"[\s\S]*resets in 30m[\s\S]*class="lim-val m" data-win-left="">n\/a</);
  assert.match(edge, /<div class="lim-meta"><span>cooling<\/span><\/div>/);
});

test("#64: Limits & Barn sheet falls back to single-bar view when windows has 1 item or is omitted", () => {
  const { g } = sheetSandbox();
  const html = g.hostSheetHtml({
    accounts: [{
      provider: "claude",
      active: "one-win",
      accounts: [
        { name: "one-win", state: "signed_in", windows: [{ id: "7d", used_pct: 60, resets_at: NOW64 + 3 * 86400 }] },
        { name: "no-wins", state: "signed_in", used_pct: 25, resets_at: NOW64 + 2 * 3600 + 15 * 60 },
        { name: "empty-wins", state: "signed_in", max_used_pct: 50, windows: [] },
      ],
    }],
  }, NOW64);

  assert.ok(!html.includes("data-lim-wins"), "0-1 window accounts do not render multi-window stack");
  const acct = (n) => html.split(`data-acct="claude/${n}"`)[1].split("data-acct=")[0];
  assert.match(acct("one-win"), /data-acct-left="40">40% left<[\s\S]*class="lim-fill a" style="width:40%"[\s\S]*<span>7d<\/span><span class="m"> · <\/span><span data-lim-reset>resets in 3d<\/span>/);
  assert.match(acct("no-wins"), /data-acct-left="75">75% left<[\s\S]*class="lim-fill g" style="width:75%"[\s\S]*<span data-lim-reset>resets in 2h 15m<\/span>/);
  assert.match(acct("empty-wins"), /data-acct-left="50">50% left<[\s\S]*class="lim-fill g" style="width:50%"/);
});

test("#64: index.html includes stacked window CSS and bumps app.js cache buster", () => {
  const html = fs.readFileSync(path.join(process.cwd(), "dist/index.html"), "utf8");
  assert.match(html, /\.lim-wins\{[^}]*flex-direction:column/);
  assert.match(html, /\.lim-wh\{[^}]*flex-wrap:wrap/);
  assert.match(html, /\.lim-wid\{[^}]*min-width:2\.5ch/);
  const m = html.match(/\/app\.js\?v=(\d+)/);
  assert.ok(m && Number(m[1]) >= 27, `app.js cache buster bumped (got ${m?.[0]})`);
});

// ---- #73: structured lane rows (repo · #issue + title + role pill, job lanes, fallback, Shed tooltip & drawer) ----

test("#73: normalizeLaneRole, parseJobLaneName, parseIssueLaneName, lookupLaneIssueTitle, and laneDisplay", () => {
  assert.equal(pure.normalizeLaneRole("rev"), "review");
  assert.equal(pure.normalizeLaneRole("review"), "review");
  assert.equal(pure.normalizeLaneRole("arch"), "architect");
  assert.equal(pure.normalizeLaneRole("impl"), "impl");
  assert.equal(pure.normalizeLaneRole("fix"), "fix");
  assert.equal(pure.normalizeLaneRole("design"), "design");
  assert.equal(pure.normalizeLaneRole("spike"), "spike");
  assert.equal(pure.normalizeLaneRole("job"), "job");
  assert.equal(pure.normalizeLaneRole("lane"), "");
  assert.equal(pure.normalizeLaneRole(""), "");

  // Scheduled job lane parsing (including hyphenated repo names and repos containing `-job-`)
  assert.deepEqual(pure.parseJobLaneName("drv-drover-job-hotspots"), { repo: "drover", job: "hotspots" });
  assert.deepEqual(pure.parseJobLaneName("drv-acme-web-job-dead-code"), { repo: "acme-web", job: "dead-code" });
  assert.deepEqual(
    pure.parseJobLaneName("drv-my-job-runner-job-audit", "my-job-runner"),
    { repo: "my-job-runner", job: "audit" },
  );
  assert.deepEqual(pure.parseJobLaneName("drv-drover-job-check-job-health"), { repo: "drover", job: "check-job-health" });
  assert.equal(pure.parseJobLaneName("drv-drover-job-"), null);
  assert.equal(pure.parseJobLaneName("drv-acme-web-42-review"), null);
  assert.equal(pure.parseJobLaneName("custom-shell"), null);

  // Issue lane name parsing
  assert.deepEqual(
    pure.parseIssueLaneName("drv-acme-apps-5037-review", "acme-apps", 5037),
    { repo: "acme-apps", issue: 5037, role: "review" },
  );
  assert.deepEqual(
    pure.parseIssueLaneName("drv-acme-apps-5037-rev"),
    { repo: "acme-apps", issue: 5037, role: "review" },
  );
  assert.equal(pure.parseIssueLaneName("drv-drover-job-hotspots"), null);
  assert.equal(pure.parseIssueLaneName("custom-shell"), null);

  // Issue title lookup priority: q.title > titlesByKey > queue > issues > recentDone / status.recent_done
  assert.equal(
    pure.lookupLaneIssueTitle("drover-ui", 73, {
      q: { repo: "drover-ui", issue: 73, title: "Title from queue entry" },
      issues: [{ repo: "drover-ui", number: 73, title: "Title from issues" }],
    }),
    "Title from queue entry",
  );
  assert.equal(
    pure.lookupLaneIssueTitle("drover-ui", 73, {
      queue: [{ repo: "drover-ui", issue: 73, stage: "impl", title: "Title from queue list" }],
    }),
    "Title from queue list",
  );
  assert.equal(
    pure.lookupLaneIssueTitle("drover-ui", 73, {
      issues: [{ repo: "drover-ui", number: 73, title: "Title from issues list" }],
    }),
    "Title from issues list",
  );
  assert.equal(
    pure.lookupLaneIssueTitle("drover-ui", 73, {
      status: { recent_done: [{ repo: "drover-ui", issue: 73, title: "Title from status recent_done" }] },
    }),
    "Title from status recent_done",
  );
  assert.equal(
    pure.lookupLaneIssueTitle("drover-ui", 73, {
      status: { queue: [{ repo: "drover-ui", issue: 73, title: "Title from status queue" }] },
    }),
    "Title from status queue",
  );
  assert.equal(pure.lookupLaneIssueTitle("drover-ui", 999, { queue: [], issues: [] }), "");

  // laneDisplay: issue lane, job lane (issue == 0), inferred issue lane, and non-drover fallback
  assert.deepEqual(
    pure.laneDisplay(
      { name: "drv-acme-apps-5037-review", repo: "acme-apps", issue: 5037, role: "rev", state: "working" },
      { queue: [{ repo: "acme-apps", issue: 5037, stage: "review", title: "Fix login timeout" }] },
    ),
    {
      kind: "issue",
      repo: "acme-apps",
      issue: 5037,
      job: "",
      title: "Fix login timeout",
      role: "review",
      rawName: "drv-acme-apps-5037-review",
    },
  );
  assert.deepEqual(
    pure.laneDisplay({ name: "drv-drover-job-hotspots", repo: "drover", issue: 0, state: "running" }),
    {
      kind: "job",
      repo: "drover",
      issue: 0,
      job: "hotspots",
      title: "",
      role: "job",
      rawName: "drv-drover-job-hotspots",
    },
  );
  assert.deepEqual(
    pure.laneDisplay({ name: "drv-acme-web-73-spike", state: "working" }, {
      issues: [{ repo: "acme-web", number: 73, title: "Investigate cache eviction" }],
    }),
    {
      kind: "issue",
      repo: "acme-web",
      issue: 73,
      job: "",
      title: "Investigate cache eviction",
      role: "spike",
      rawName: "drv-acme-web-73-spike",
    },
  );
  assert.deepEqual(
    pure.laneDisplay({ name: "manual-debug-shell", state: "running" }),
    {
      kind: "fallback",
      repo: "",
      issue: 0,
      job: "",
      title: "",
      role: "",
      rawName: "manual-debug-shell",
    },
  );
});

test("#73: [lanes] renders structured issue headers with titles and role pills, job lanes, fallbacks, and Shed tooltips without redundant drv-* text", () => {
  const { t, host } = sheetSandbox({
    status: {
      repos: [
        { name: "acme-apps", provider: "anvil", slug: "acme-apps" },
        { name: "drover", provider: "anvil", slug: "drover" },
      ],
      open_asks: [],
      recent_done: [{ repo: "acme-apps", issue: 5039, title: "Clean up stale worker sockets" }],
    },
    queue: [
      { repo: "acme-apps", issue: 5037, stage: "review", title: "Fix retry loop in webhook dispatcher" },
      { repo: "acme-apps", issue: 5038, stage: "fix" },
    ],
    issues: [
      { repo: "acme-apps", number: 5038, title: "Harden TLS cert reload on startup" },
      { repo: "drover", number: 12, title: "Explore incremental index compaction" },
    ],
    lanes: [
      { name: "drv-acme-apps-5037-review", repo: "acme-apps", issue: 5037, role: "rev", state: "working", model: "claude-opus-4-6" },
      { name: "drv-acme-apps-5038-fix", repo: "acme-apps", issue: 5038, role: "fix", state: "working" },
      { name: "drv-drover-12-spike", repo: "drover", issue: 12, role: "spike", state: "running" },
      { name: "drv-acme-apps-5039-impl", repo: "acme-apps", issue: 5039, role: "impl", state: "exited", exit: 0 },
      { name: "drv-drover-job-hotspots", repo: "drover", issue: 0, role: "job", state: "running" },
      { name: "drv-acme-apps-job-dead-code", issue: 0, state: "running" },
      { name: "manual-shell", state: "running" },
    ],
  });
  t.renderLanes();
  const rowOf = (name) => host.innerHTML.split(`data-lane-name="${name}"`)[1].split(/data-lane-name=|data-lane-group=|<p class="sh/)[0];
  const visibleText = (frag) => frag.replace(/^[^>]*>/, "").replace(/<[^>]+>/g, " ").replace(/\s+/g, " ").trim();

  // Issue lane with title from queue: repo · #issue + title, single deduplicated [review] pill, no drv- or repo#issue duplication
  const revRow = rowOf("drv-acme-apps-5037-review");
  assert.match(revRow, /^ title="drv-acme-apps-5037-review"/, "row carries raw Shed session ID as hover tooltip");
  assert.match(revRow, /data-lane-head="issue" title="drv-acme-apps-5037-review"/, "header carries raw Shed tooltip");
  assert.match(revRow, /<b>acme-apps<\/b> <span class="m">·<\/span> <b>#5037<\/b>/);
  assert.match(revRow, /data-lane-title>Fix retry loop in webhook dispatcher</);
  assert.match(revRow, /data-stage="review" data-lane-role="review">review</, "deduplicated stage+role pill");
  assert.equal((revRow.match(/data-lane-role=/g) || []).length, 1, "only one role pill rendered");
  assert.ok(!visibleText(revRow).includes("drv-"), "no drv- prefix in visible issue lane text");
  assert.ok(!visibleText(revRow).includes("acme-apps#5037"), "no duplicate repo#issue in visible text");

  // Issue lane with title looked up from state.issues + [fix] pill
  const fixRow = rowOf("drv-acme-apps-5038-fix");
  assert.match(fixRow, /<b>acme-apps<\/b> <span class="m">·<\/span> <b>#5038<\/b>/);
  assert.match(fixRow, /data-lane-title>Harden TLS cert reload on startup</);
  assert.match(fixRow, /class="lbl stage role s-a" data-stage="fix" data-lane-role="fix">fix</);
  assert.ok(!visibleText(fixRow).includes("drv-"), "no drv- prefix in visible fix lane text");

  // Issue lane with [spike] role pill (no queue entry)
  const spikeRow = rowOf("drv-drover-12-spike");
  assert.match(spikeRow, /<b>drover<\/b> <span class="m">·<\/span> <b>#12<\/b>/);
  assert.match(spikeRow, /data-lane-title>Explore incremental index compaction</);
  assert.match(spikeRow, /class="lbl role s-p" data-lane-role="spike">spike</);

  // Recent/exited issue lane with title from status.recent_done
  const doneRow = rowOf("drv-acme-apps-5039-impl");
  assert.match(doneRow, /<b>acme-apps<\/b> <span class="m">·<\/span> <b>#5039<\/b>/);
  assert.match(doneRow, /data-lane-title>Clean up stale worker sockets</);
  assert.match(doneRow, /class="lbl role s-g" data-lane-role="impl">impl</);

  // Scheduled job lanes (issue == 0): repo · job + [job] pill, raw Shed ID preserved in tooltip
  const jobRow = rowOf("drv-drover-job-hotspots");
  assert.match(jobRow, /^ title="drv-drover-job-hotspots"/);
  assert.match(jobRow, /data-lane-head="job" title="drv-drover-job-hotspots"/);
  assert.match(jobRow, /<b>drover<\/b> <span class="m">·<\/span> <b>hotspots<\/b>/);
  assert.match(jobRow, /class="lbl role s-c" data-lane-role="job">job</);
  assert.ok(!visibleText(jobRow).includes("drv-"), "no drv- prefix in visible job lane text");

  const jobRow2 = rowOf("drv-acme-apps-job-dead-code");
  assert.match(jobRow2, /<b>acme-apps<\/b> <span class="m">·<\/span> <b>dead-code<\/b>/);
  assert.match(jobRow2, /class="lbl role s-c" data-lane-role="job">job</);
  assert.ok(!visibleText(jobRow2).includes("drv-"));

  // Non-drover fallback lane: displays raw lane.name cleanly without a bogus role pill
  const fbRow = rowOf("manual-shell");
  assert.match(fbRow, /data-lane-head="fallback" title="manual-shell"/);
  assert.match(fbRow, /<b>manual-shell<\/b>/);
  assert.ok(!fbRow.includes("data-lane-role"), "fallback lane without role omits bogus role pill");
});

test("#73: lane detail drawer preserves raw Shed session ID alongside structured summary and escapes XSS", () => {
  const { g, t, host } = sheetSandbox({
    status: { repos: [{ name: "acme-apps", provider: "anvil", slug: "acme-apps" }], open_asks: [] },
    queue: [{ repo: "acme-apps", issue: 5037, stage: "review", title: "Fix <script>xss()</script> in router" }],
    lanes: [
      {
        name: 'drv-acme-apps-5037-review',
        repo: "acme-apps",
        issue: 5037,
        role: "rev",
        state: "working",
      },
      {
        name: "drv-drover-job-hotspots",
        repo: "drover",
        issue: 0,
        state: "running",
      },
      {
        name: 'drv-<r>-job-<j>"x',
        issue: 0,
        state: "running",
      },
    ],
  });

  // Drawer header for issue lane shows both structured summary AND raw Shed ID for shed attach / stop / kill
  const issueHdr = g.laneSheetHeaderHtml(
    { name: "drv-acme-apps-5037-review", repo: "acme-apps", issue: 5037, role: "rev", state: "working" },
    { repo: "acme-apps", issue: 5037, stage: "review", title: "Fix <script>xss()</script> in router" },
    NOW48,
  );
  assert.match(issueHdr, /data-lane-sheet-summary><b>acme-apps<\/b> <span class="m">·<\/span> <b>#5037<\/b> <span class="lane-sheet-title">Fix &lt;script&gt;xss\(\)&lt;\/script&gt; in router<\/span><\/p>/);
  assert.match(issueHdr, /data-lane-shed>drv-acme-apps-5037-review<\/code>/);
  assert.match(issueHdr, /force kill <b>drv-acme-apps-5037-review<\/b>\?/);
  assert.match(issueHdr, /data-stage="review" data-lane-role="review">review</);
  assert.ok(!issueHdr.includes("<script>xss()"), "issue title escaped in drawer");

  // Drawer header for job lane shows repo · job, [job] pill, and raw Shed ID
  const jobHdr = g.laneSheetHeaderHtml(
    { name: "drv-drover-job-hotspots", repo: "drover", issue: 0, state: "running" },
    null,
    NOW48,
  );
  assert.match(jobHdr, /data-lane-sheet-summary><b>drover<\/b> <span class="m">·<\/span> <b>hotspots<\/b><\/p>/);
  assert.match(jobHdr, /data-lane-shed>drv-drover-job-hotspots<\/code>/);
  assert.match(jobHdr, /data-lane-role="job">job</);

  // XSS in job name, repo, and tooltip attributes
  t.renderLanes();
  assert.ok(!host.innerHTML.includes("<script>xss()"), "XSS title escaped in lane rows");
  assert.ok(!host.innerHTML.includes("<r>") && !host.innerHTML.includes("<j>"), "XSS job/repo escaped");
  assert.ok(host.innerHTML.includes("&lt;r&gt;") && host.innerHTML.includes("&lt;j&gt;&quot;x"));
});

test("#73: index.html includes 390px-safe structured lane header & role pill CSS and bumps app.js cache buster", () => {
  const html = fs.readFileSync(path.join(process.cwd(), "dist/index.html"), "utf8");
  assert.match(html, /\.lbl\.stage\.s-g,\.lbl\.role\.s-g\{/);
  assert.match(html, /\.lbl\.stage\.s-a,\.lbl\.role\.s-a\{/);
  assert.match(html, /\.lane-head\{[^}]*display:flex[^}]*min-width:0[^}]*max-width:100%[^}]*overflow:hidden/);
  assert.match(html, /\.lane-id\{[^}]*text-overflow:ellipsis[^}]*white-space:nowrap/);
  assert.match(html, /\.lane-title\{[^}]*min-width:0[^}]*text-overflow:ellipsis[^}]*white-space:nowrap/);
  assert.match(html, /\.lane-shed-row\{[^}]*overflow-wrap:anywhere/);
  const m = html.match(/\/app\.js\?v=(\d+)/);
  assert.ok(m && Number(m[1]) >= 29, `app.js cache buster bumped (got ${m?.[0]})`);
});

// ---- #70: outside-agent & draft PRs in Queue with 1-tap [adopt] and [mark ready] ----

const NOW70 = 1_750_000_000;
const STATUS70 = {
  repos: [
    {
      name: "alpha",
      provider: "anvil",
      slug: "alpha",
      in_flight: 1,
      configured_cap: 3,
      external_prs: [
        {
          number: 41,
          title: "Add caching layer",
          head_branch: "claude/cache",
          base_branch: "staging",
          draft: true,
          issue: 12,
          author: "claude",
          url: "http://127.0.0.1:7781/api/v1/repos/alpha/pulls/41",
          updated_at: NOW70 - 1800,
        },
        {
          number: 42,
          title: "Fix retry backoff",
          head_branch: "codex/retry",
          base_branch: "staging",
          draft: false,
          issue: null,
          author: "codex",
          url: "http://127.0.0.1:7781/api/v1/repos/alpha/pulls/42",
          updated_at: NOW70 - 600,
        },
      ],
    },
    {
      name: "beta",
      provider: "anvil",
      slug: "beta",
      in_flight: 0,
      configured_cap: 2,
      external_prs: [
        {
          number: 7,
          title: "Refactor parser",
          head_branch: "feat/parser",
          base_branch: "main",
          draft: false,
          issue: 3,
          author: "dev",
          updated_at: NOW70 - 3600,
        },
      ],
    },
    {
      name: "gamma",
      provider: "anvil",
      slug: "gamma",
      in_flight: 0,
      configured_cap: 2,
    },
  ],
  queue_items: [
    { repo: "alpha", issue: 19, stage: "impl", pr_number: 55, pr_draft: true },
  ],
  open_asks: [],
};

test("#70: pure helpers collect, dedupe, tally, filter outside/draft PRs and build action payloads", () => {
  // Graceful empty fallback when external_prs / pr_draft are absent or null
  assert.deepEqual(pure.collectExternalAndDraftPrs({ status: { repos: [{ name: "a" }] }, queue: [] }), []);
  assert.deepEqual(pure.collectExternalAndDraftPrs({ status: { repos: [{ name: "a", external_prs: null }] }, queue: [] }), []);
  assert.deepEqual(pure.tallyExternalPrs([]), { draft: 0, outside: 0, total: 0 });
  assert.equal(pure.repoPrCounts({ repos: [{ name: "a" }] }, []).size, 0);
  assert.equal(pure.isPrDraft({ repo: "a", issue: 1, pr_number: 2 }, { repos: [] }), false);

  // isPrDraft checks item.pr_draft and /api/v1/status queue_items (top-level or per-repo)
  assert.equal(pure.isPrDraft({ repo: "alpha", issue: 19, pr_number: 55 }, STATUS70), true);
  assert.equal(pure.isPrDraft({ repo: "alpha", issue: 20, pr_number: 56, pr_draft: true }, {}), true);
  assert.equal(
    pure.isPrDraft(
      { repo: "beta", issue: 9, pr_number: 90 },
      { repos: [{ name: "beta", queue_items: [{ issue: 9, pr_number: 90, pr_draft: true }] }] },
    ),
    true,
  );

  // Collects external PRs + tracked draft PRs, deduping by repo#pr and sorting drafts first
  const queue = [
    { repo: "alpha", issue: 19, stage: "impl", pr_number: 55, title: "Tracked draft PR" },
    { repo: "alpha", issue: 12, stage: "review", pr_number: 41, pr_draft: true },
    { repo: "alpha", issue: 99, stage: "merged", pr_number: 88, pr_draft: true },
  ];
  const all = pure.collectExternalAndDraftPrs({ status: STATUS70, queue });
  assert.deepEqual(
    all.map((p) => `${p.repo}#${p.number}:d=${p.draft ? 1 : 0}:e=${p.external ? 1 : 0}:t=${p.tracked ? 1 : 0}`),
    [
      "alpha#41:d=1:e=1:t=1",
      "alpha#55:d=1:e=0:t=1",
      "alpha#42:d=0:e=1:t=0",
      "beta#7:d=0:e=1:t=0",
    ],
    "drafts sort before ready outside PRs; merged drafts are excluded; duplicate repo#pr merges tracked state",
  );
  assert.deepEqual(pure.tallyExternalPrs(all), { draft: 2, outside: 2, total: 4 });

  // Repo filter & search filter
  assert.deepEqual(
    pure.collectExternalAndDraftPrs({ status: STATUS70, queue, repoFilter: "beta" }).map((p) => p.number),
    [7],
  );
  assert.deepEqual(
    pure.collectExternalAndDraftPrs({ status: STATUS70, queue, search: "codex/retry" }).map((p) => p.number),
    [42],
  );
  assert.deepEqual(
    pure.collectExternalAndDraftPrs({ status: STATUS70, queue, search: "draft" }).map((p) => p.number),
    [41, 55],
  );

  // Per-repo counts
  const counts = pure.repoPrCounts(STATUS70, queue);
  assert.deepEqual(counts.get("alpha"), { draft: 2, outside: 1, total: 3 });
  assert.deepEqual(counts.get("beta"), { draft: 0, outside: 1, total: 1 });
  assert.equal(counts.get("gamma"), undefined);
  assert.deepEqual(
    pure.prCountParts({ draft: 2, outside: 1 }).map((p) => p.text),
    ["draft 2", "outside 1"],
  );

  // Action path & payload builders
  assert.equal(pure.markPrReadyPath("my repo", 41), "/api/v1/repos/my%20repo/pulls/41/ready");
  assert.deepEqual(pure.adoptPrPayload({ repo: "alpha", number: 41, issue: 12 }), {
    repo: "alpha",
    from_pr: 41,
    actor: "ui",
    issue: 12,
  });
  assert.deepEqual(pure.adoptPrPayload({ repo: "alpha", number: 42 }), {
    repo: "alpha",
    from_pr: 42,
    actor: "ui",
  });
});

test("#70: Queue hides outside/draft strip and pills when empty, and renders pills, strip, badges, and actions when present", () => {
  // Empty fallback: zero pills, zero strip
  const empty = sheetSandbox({
    status: { repos: [{ name: "gamma", in_flight: 0, configured_cap: 2 }], open_asks: [] },
    queueFilter: "queued",
    queue: [{ repo: "gamma", issue: 1, stage: "impl", pr_number: 10 }],
  });
  empty.t.renderQueue();
  assert.ok(!empty.host.innerHTML.includes("data-ext-prs-sec"), "empty status hides outside/draft strip");
  assert.ok(!empty.host.innerHTML.includes("data-ext-prs-jump"), "empty status hides header pill");
  assert.ok(!empty.host.innerHTML.includes("chip-pr"), "empty status adds no repo chip pill");
  assert.ok(!empty.host.innerHTML.includes("data-pr-draft"), "non-draft PR row omits draft badge");

  // Populated Queue: repo chip pills, header pill, collapsible strip, tracked draft row badge
  const sb = sheetSandbox({
    status: STATUS70,
    queueFilter: "queued",
    queue: [
      { repo: "alpha", issue: 19, stage: "impl", pr_number: 55, pr_draft: true, title: "WIP draft feature" },
      { repo: "alpha", issue: 21, stage: "review", pr_number: 58, pr_draft: false, title: "Ready PR" },
    ],
    issues: [{ repo: "alpha", number: 19, title: "WIP draft feature" }],
  });
  sb.t.renderQueue();
  const html = sb.host.innerHTML;

  // Repo chip pills: alpha has draft 2 + outside 1; beta has outside 1; gamma has none
  const chip = (r) => html.split(`data-active-repo="${r}"`)[1].split("</button>")[0];
  assert.match(chip("alpha"), /data-repo-draft="2">draft 2<\/i> <i class="chip-pr outside" data-repo-outside="1">outside 1<\/i>/);
  assert.match(chip("beta"), /data-repo-outside="1">outside 1<\/i>/);
  assert.ok(!chip("gamma").includes("chip-pr"), "repo with no external/draft PRs has clean chip");

  // Queue header pill shows scoped total (draft 2, outside 2)
  assert.match(html, /data-ext-prs-jump[^>]*><span><i class="chip-pr draft" data-hdr-draft="2">draft 2<\/i> <i class="chip-pr outside" data-hdr-outside="2">outside 2<\/i><\/span>/);

  // Collapsible outside / draft PRs strip renders PR #, title, branch, tags, Anvil link, [mark ready], [adopt]
  assert.match(html, /<details class="ext-sec" data-ext-prs-sec open>/);
  assert.match(html, /outside \/ draft PRs \(4\)/);
  const extRow = (r, n) => html.split(`data-ext-pr-repo="${r}" data-ext-pr-num="${n}"`)[1].split("</div>")[0] + html.split(`data-ext-pr-repo="${r}" data-ext-pr-num="${n}"`)[1].split("data-ext-pr-repo=")[0];
  const r41 = extRow("alpha", 41);
  assert.match(r41, /<a class="lnk" href="https:\/\/localhost:3443\/alpha\/pulls\/41" target="_blank" rel="noopener" data-ext-pr-link>PR #41<\/a>/);
  assert.match(r41, /Add caching layer/);
  assert.match(r41, /data-ext-tag="draft">draft<\/span> <span class="lbl outside" data-ext-tag="outside">outside<\/span>/);
  assert.match(r41, /data-ext-branch title="claude\/cache → staging">claude\/cache<\/span>/);
  assert.match(r41, /data-ext-issue>#12<\/span>/);
  assert.match(r41, /data-pr-ready-repo="alpha" data-pr-ready-num="41"[^>]*><span>mark ready<\/span>/);
  assert.match(r41, /data-pr-adopt-repo="alpha" data-pr-adopt-num="41" data-pr-adopt-issue="12"[^>]*><span>adopt<\/span>/);

  const r42 = extRow("alpha", 42);
  assert.ok(!r42.includes("data-pr-ready-repo"), "ready outside PR has no [mark ready] button");
  assert.ok(!r42.includes("data-pr-adopt-repo"), "unlinked outside PR omits [adopt] button");

  const r7 = extRow("beta", 7);
  assert.ok(!r7.includes("data-pr-ready-repo"), "ready outside PR has no [mark ready] button");
  assert.match(r7, /data-pr-adopt-repo="beta" data-pr-adopt-num="7" data-pr-adopt-issue="3"[^>]*><span>adopt<\/span>/);

  const r55 = extRow("alpha", 55);
  assert.match(r55, /data-ext-tag="draft">draft<\/span> <span class="lbl queued" data-ext-tag="tracked">tracked<\/span>/);
  assert.match(r55, /data-pr-ready-repo="alpha" data-pr-ready-num="55"/, "tracked draft PR shows [mark ready]");
  assert.ok(!r55.includes("data-pr-adopt-repo"), "already-tracked draft PR omits [adopt]");

  // Tracked queue row shows draft badge on pr_draft: true, omits on pr_draft: false
  const qRow = (n) => html.split(`data-issue-num="${n}"`)[1].split("data-issue-num=")[0];
  assert.match(qRow(19), /<span class="lbl draft" data-pr-draft>draft<\/span>/);
  assert.ok(!qRow(21).includes("data-pr-draft"));

  // Repo filter scopes the strip & header pill; collapsed state hides rows; XSS payloads are escaped
  sb.ctx.state.repoFilter = "beta";
  sb.t.renderQueue();
  assert.match(sb.host.innerHTML, /outside \/ draft PRs \(1\)/);
  assert.ok(sb.host.innerHTML.includes('data-ext-pr-repo="beta" data-ext-pr-num="7"'));
  assert.ok(!sb.host.innerHTML.includes('data-ext-pr-repo="alpha"'));

  sb.ctx.state.extPrsExpanded = false;
  sb.t.renderQueue();
  assert.match(sb.host.innerHTML, /<details class="ext-sec" data-ext-prs-sec>/);
  assert.ok(!sb.host.innerHTML.includes("data-ext-prs-list"), "collapsed strip omits rows");

  const xssHtml = sb.g.externalPrsSectionHtml([{
    repo: "r<1>",
    number: 9,
    title: "<img src=x onerror=alert(1)>",
    head_branch: "feat/<bad>",
    base_branch: "main",
    draft: true,
    issue: null,
    author: "<script>",
    url: "javascript:alert(1)",
    updated_at: NOW70 - 60,
    external: true,
    tracked: false,
  }], { expanded: true, nowSec: NOW70 });
  assert.ok(!xssHtml.includes("<img") && !xssHtml.includes("<script>") && !xssHtml.includes("javascript:"), "XSS fields escaped and non-http URL dropped");
});

test("#70: renderQueue scopes [data-pr-ready-repo] and [data-pr-adopt-repo] listeners to #main, not open sheets", () => {
  const { t, ctx, host } = boardSandbox({ tab: "queue", status: STATUS70, queue: [] });
  let sheetReadyBindings = 0;
  let mainReadyBindings = 0;
  const sheetBtn = {
    dataset: { prReadyRepo: "alpha", prReadyNum: "55" },
    addEventListener: () => { sheetReadyBindings++; },
  };
  const mainBtn = {
    dataset: { prReadyRepo: "alpha", prReadyNum: "41" },
    addEventListener: () => { mainReadyBindings++; },
  };
  ctx.document.querySelectorAll = (sel) => (sel === "[data-pr-ready-repo]" ? [sheetBtn, mainBtn] : []);
  host.querySelectorAll = (sel) => (sel === "[data-pr-ready-repo]" ? [mainBtn] : []);

  t.renderQueue();
  t.renderQueue();
  assert.equal(sheetReadyBindings, 0, "renderQueue must not attach listeners to sheet buttons outside #main");
  assert.equal(mainReadyBindings, 2, "renderQueue binds #main buttons on each render");
});

test("#70: Issue detail sheet shows draft badge and [mark ready] action for draft PRs", async () => {
  const apiCalls = [];
  const toasts = [];
  let closed = 0;
  let refreshed = 0;
  const sb = issueSheetSandbox({
    status: STATUS70,
    queue: [
      { repo: "alpha", issue: 19, stage: "impl", pr_number: 55, pr_draft: true },
      { repo: "alpha", issue: 21, stage: "review", pr_number: 58, pr_draft: false },
    ],
    events: [],
  });
  Object.assign(sb.ctx, {
    api: async (url, opts) => { apiCalls.push([url, opts?.method, opts?.body]); return { ok: true }; },
    showToast: (m, t) => toasts.push([m, t]),
    closeSheet: () => { closed++; },
    refresh: () => { refreshed++; },
  });

  // Draft PR: shows draft badge and #iss-mark-ready button; clicking calls /ready and closes sheet
  const draftSheet = sb.open({ repo: "alpha", number: 19, title: "WIP draft feature" });
  assert.match(draftSheet.html, /<span class="lbl draft" data-pr-draft>draft<\/span>/);
  assert.match(draftSheet.html, /id="iss-mark-ready"[^>]*data-pr-ready-repo="alpha" data-pr-ready-num="55"[^>]*><span>mark ready<\/span>/);
  await sb.el("iss-mark-ready").click();
  assert.deepEqual(apiCalls, [
    ["/api/v1/repos/alpha/pulls/55/ready", "POST", JSON.stringify({ actor: "ui" })],
  ]);
  assert.equal(closed, 1, "sheet closes after successful mark ready");
  assert.equal(refreshed, 1, "board refreshes after mark ready");
  assert.deepEqual(toasts[0], ["marked alpha PR #55 ready", "g"]);

  // Non-draft PR: omits draft badge and #iss-mark-ready button
  const readySheet = sb.open({ repo: "alpha", number: 21, title: "Ready PR" });
  assert.ok(!readySheet.html.includes("data-pr-draft"), "ready PR omits draft badge in sheet");
  assert.equal(sb.el("iss-mark-ready"), null, "ready PR omits [mark ready] button in sheet");

  // Malformed PR number from API is rejected by posInt and never injected into HTML attributes
  const badPrSheet = sb.open({ repo: "alpha", number: 22, title: "Bad PR", pr_number: '55" onclick="alert(1)', pr_draft: true });
  assert.ok(!badPrSheet.html.includes("onclick="), "malformed pr_number cannot inject HTML attributes");
  assert.equal(sb.el("iss-mark-ready"), null, "malformed pr_number omits [mark ready] button");
});

test("#70: markPrReady and adoptExternalPr hit expected endpoints, guard busy state, and handle 422/errors", async () => {
  const { ctx } = boardSandbox({ tab: "queue", status: STATUS70, queue: [] });
  const calls = [];
  const toasts = [];
  let refreshed = 0;
  let nextHandler = async () => ({ ok: true });
  Object.assign(ctx, {
    api: async (url, opts) => {
      calls.push([url, opts?.method, opts?.body ? JSON.parse(opts.body) : null]);
      return nextHandler(url, opts);
    },
    showToast: (m, t) => toasts.push([m, t]),
    refresh: () => { refreshed++; },
  });

  // 1. adoptExternalPr with linked issue posts { repo, from_pr, issue, actor } to /api/v1/queue
  assert.equal(await ctx.adoptExternalPr("alpha", 41, 12), true);
  assert.deepEqual(calls.at(-1), ["/api/v1/queue", "POST", { repo: "alpha", from_pr: 41, actor: "ui", issue: 12 }]);
  assert.deepEqual(toasts.at(-1), ["adopted alpha#12 (PR #41)", "g"]);
  assert.equal(refreshed, 1);

  // 2. adoptExternalPr without issue surfaces the backend's 422 without retrying /api/v1/queue/adopt
  calls.length = 0;
  nextHandler = async () => { throw new Error("422: missing field `issue`"); };
  assert.equal(await ctx.adoptExternalPr("alpha", 42, null), false);
  assert.deepEqual(calls, [
    ["/api/v1/queue", "POST", { repo: "alpha", from_pr: 42, actor: "ui" }],
  ]);
  assert.deepEqual(toasts.at(-1), ["adopt failed: 422: missing field `issue`", "r"]);
  assert.equal(refreshed, 1, "failed adopt does not trigger refresh");
  assert.equal(ctx.state.prActionBusy.size, 0, "busy state cleared after 422 failure");

  // 3. adoptExternalPr does NOT retry on semantic rejections (including errors mentioning 422)
  calls.length = 0;
  nextHandler = async () => { throw new Error("BASE_MISMATCH: PR #422 base branch must be staging"); };
  assert.equal(await ctx.adoptExternalPr("alpha", 422, 12), false);
  assert.equal(calls.length, 1, "semantic rejection must not retry");
  assert.deepEqual(toasts.at(-1), ["adopt failed: BASE_MISMATCH: PR #422 base branch must be staging", "r"]);

  // 4. markPrReady guards against concurrent duplicate clicks on the same PR
  calls.length = 0;
  let release;
  nextHandler = () => new Promise((res) => { release = () => res({ ok: true }); });
  const p1 = ctx.markPrReady("alpha", 41);
  assert.equal(await ctx.markPrReady("alpha", 41), false, "second tap ignored while busy");
  assert.equal(calls.length, 1);
  release();
  assert.equal(await p1, true);
  assert.deepEqual(calls[0], ["/api/v1/repos/alpha/pulls/41/ready", "POST", { actor: "ui" }]);
  assert.equal(ctx.state.prActionBusy.size, 0, "busy state cleared after completion");
});

test("#70: index.html includes outside/draft PR CSS and bumps app.js cache buster", () => {
  const html = fs.readFileSync(path.join(process.cwd(), "dist/index.html"), "utf8");
  assert.match(html, /\.lbl\.draft\{/);
  assert.match(html, /\.lbl\.outside\{/);
  assert.match(html, /\.ext-sec\{/);
  assert.match(html, /\.btn-ready\{/);
  assert.match(html, /\.btn-adopt\{/);
  const m = html.match(/\/app\.js\?v=(\d+)/);
  assert.ok(m && Number(m[1]) >= 28, `app.js cache buster bumped (got ${m?.[0]})`);
});


