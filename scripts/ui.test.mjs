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
  const files = { "/": "<html>", "/app.js": "x", "/scene.js": "y", "/board.css": "z", "/assets/build.js": "w" };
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
  assert.ok(appSrc.includes("from '/assets/build.js"), "build.js import missing");
  assert.ok(appSrc.includes("builds.seen('x-build', r.headers.get('x-build'))"), "x-build header unchecked");
  assert.ok(appSrc.includes("builds.seen('ui_build', status?.ui_build)"), "status.ui_build unchecked");
  assert.ok(appSrc.includes("addEventListener('visibilitychange', probeBuild)"), "resume probe missing");
  assert.ok(fs.existsSync(path.join(process.cwd(), "dist/build.js")), "dist/build.js missing");
});
