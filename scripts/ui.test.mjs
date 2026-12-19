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
