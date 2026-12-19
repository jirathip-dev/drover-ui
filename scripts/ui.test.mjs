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
