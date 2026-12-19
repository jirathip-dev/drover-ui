import fs from "node:fs";
import path from "node:path";
import { execFileSync } from "node:child_process";

const root = process.cwd();
const fail = (msg) => {
  console.error(`FAIL: ${msg}`);
  process.exit(1);
};

// 1. JS syntax check on every UI module, in dist/ and web/src/
const MODULES = ["app.js", "scene.js", "build.js", "push.js"];
for (const rel of MODULES.flatMap((m) => [`dist/${m}`, `web/src/${m}`])) {
  const fp = path.join(root, rel);
  if (!fs.existsSync(fp)) fail(`missing ${rel}`);
  execFileSync(process.execPath, ["--check", fp], { stdio: "inherit" });
}

// 2. every dist/ module must stay byte-identical to its web/src/ source
for (const m of MODULES) {
  if (fs.readFileSync(path.join(root, "dist", m), "utf8") !== fs.readFileSync(path.join(root, "web/src", m), "utf8")) {
    fail(`dist/${m} and web/src/${m} have diverged`);
  }
}
const distJs = MODULES.map((m) => fs.readFileSync(path.join(root, "dist", m), "utf8")).join("\n");

// 3. Static hygiene & security checks (no eval, no inline on*= handlers, no raw tokens)
const html = fs.readFileSync(path.join(root, "dist/index.html"), "utf8");
for (const [label, re, text] of [
  ["eval() in dist JS", /\beval\s*\(/, distJs],
  ["new Function() in dist JS", /\bnew\s+Function\s*\(/, distJs],
  ["inline on*= handler in index.html", /\son(click|load|error|input|change)\s*=/i, html],
  ["leaked token literal", /(ghp_|github_pat_|sk-ant-|sk-proj-)/, distJs + html],
]) {
  if (re.test(text)) fail(`disallowed pattern: ${label}`);
}

// 4. Required CSS & HTML elements
if (!fs.existsSync(path.join(root, "dist/board.css"))) fail("missing dist/board.css");
for (const id of ["sprites-host", "cards", "hlt", "main", "nav", "sheet"]) {
  if (!html.includes(`id="${id}"`)) fail(`index.html missing #${id}`);
}

// 5. Validate every colour scheme JSON
const schemesDir = path.join(root, "dist/schemes");
const schemeFiles = fs.readdirSync(schemesDir).filter((f) => f.endsWith(".json"));
if (schemeFiles.length < 10) fail(`expected >= 10 schemes, found ${schemeFiles.length}`);
for (const f of schemeFiles) {
  const parsed = JSON.parse(fs.readFileSync(path.join(schemesDir, f), "utf8"));
  const obj = parsed.schemes ? parsed.schemes.dark : parsed;
  if (!obj || !obj.tokens || !obj.tokens["--bg"] || !obj.tokens["--fg"]) {
    fail(`scheme ${f} missing --bg/--fg tokens`);
  }
}

// 6. Validate every sprite pack (farm, bush, garden, kitchen)
for (const pack of ["farm", "bush", "garden", "kitchen"]) {
  const pdir = path.join(root, "dist/packs", pack);
  const tj = JSON.parse(fs.readFileSync(path.join(pdir, "theme.json"), "utf8"));
  if (!tj.row_sprites || !tj.actions) fail(`pack ${pack}/theme.json missing row_sprites/actions`);
  const svg = fs.readFileSync(path.join(pdir, "sprites.svg"), "utf8");
  if (!svg.includes("<g ") || !svg.includes("</g>")) fail(`pack ${pack}/sprites.svg invalid`);
}

// 7. PWA app icon + manifest: authentic v1 horse, not a sprite-pack icon
for (const [tag, href] of [
  ["manifest", "/manifest.webmanifest"],
  ["icon", "/icon-192.png"],
  ["apple-touch-icon", "/icon-180.png"],
]) {
  if (!html.includes(`<link rel="${tag}" href="${href}">`)) fail(`index.html missing <link rel="${tag}" href="${href}">`);
}
if (/rel="(icon|apple-touch-icon)"[^>]*href="\/packs\//.test(html)) fail("index.html app icon must not point at a sprite pack");
const manifest = JSON.parse(fs.readFileSync(path.join(root, "dist/manifest.webmanifest"), "utf8"));
if (!Array.isArray(manifest.icons) || manifest.icons.length === 0) fail("manifest.webmanifest has no icons");
for (const ic of manifest.icons) {
  const fp = path.join(root, "dist", ic.src);
  if (!fs.existsSync(fp)) fail(`manifest icon missing: dist/${ic.src}`);
  const buf = fs.readFileSync(fp);
  if (buf.readUInt32BE(0) !== 0x89504e47) fail(`manifest icon ${ic.src} is not a PNG`);
  const [w, h] = ic.sizes.split("x").map(Number);
  if (buf.readUInt32BE(16) !== w || buf.readUInt32BE(20) !== h) fail(`manifest icon ${ic.src} is not ${ic.sizes}`);
}

// 8. every manifest shortcut's query params must be read by the board, or the shortcut silently opens the plain board
for (const sc of manifest.shortcuts || []) {
  for (const key of new URL(sc.url, "https://x/").searchParams.keys()) {
    if (!distJs.includes(`get('${key}')`)) fail(`manifest shortcut "${sc.name}" uses ?${key}= but no module reads it`);
  }
}

console.log(`drover-ui checks OK (${schemeFiles.length} schemes, 4 sprite packs, syntax + hygiene clean)`);
