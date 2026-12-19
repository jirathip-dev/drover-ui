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
  const main = { innerHTML: "", addEventListener() {}, focus() {}, setSelectionRange() {} };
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
      slice(appSrc, "function spriteIcon(", "let loading") +
      slice(appSrc, "const STAGE_TONES", "function renderScene(") +
      slice(appSrc, "function sparkSvg(", "function classifyEvent(") +
      slice(appSrc, "function renderLanes(", "function openSheet(") +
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
  const row = (n) => main.innerHTML.split(`data-lane-name="${n}"`)[1].split("</div>\n    </div>")[0];
  assert.match(row("l1"), /data-stage="design"/);
  assert.match(row("l2"), /data-stage="verify"/);
  assert.ok(!row("l3").includes("data-stage"));
});

test("an ask-opened event sheet renders the open ask's full card", () => {
  assert.ok(appSrc.includes("renderAskCards(root.querySelector('[data-ask-sheet]'), [ask])"));
});
