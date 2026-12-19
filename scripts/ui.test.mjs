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
        "\nexport { TABS, MOMENT_MS, queueMoment, laneMoment, momentSnapshot, diffMoments, eventMoments, uniqueMoments, keyAction, repoOrder, toTopOrder, parseBlockers };",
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
  const files = { "/": "<html>", "/app.js": "x", "/scene.js": "y", "/board.css": "z", "/build.js": "w" };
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
