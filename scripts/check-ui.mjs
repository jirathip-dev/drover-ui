import fs from "node:fs";
import path from "node:path";
import { execFileSync } from "node:child_process";

const root = process.cwd();
const fail = (msg) => {
  console.error(`FAIL: ${msg}`);
  process.exit(1);
};

import "./design.mjs";
import {checkAdapters} from "./parity.mjs";
checkAdapters();
import "./web-id.mjs";
const app = "crates/drover-web/src/";
const modules = fs.readdirSync(app, {recursive:true}).filter(p => p.endsWith(".rs")).map(p=>fs.readFileSync(app+p,"utf8")).join("\n");
const files = fs.readdirSync("dist",{recursive:true});
const distJs=fs.readFileSync("dist/drover_web.js","utf8");
if(files.filter(p=>p.endsWith(".js")).join()!=="drover_web.js")fail("Only the generated WASM module may ship");
if(files.some(p=>/desk|scene|packs|threads/.test(p))) fail("Retired assets in dist");
if(!WebAssembly.validate(fs.readFileSync("dist/drover_web_bg.wasm")))fail("Invalid WASM");
execFileSync(process.execPath,["--check","--input-type=module"],{input:distJs});
if(!distJs.includes("void __wbg_init();")||!distJs.includes("drover_web_bg.wasm"))fail("Missing bootstrap");
if(/inner_html|dangerously_set|set_inner_html|js_sys::eval/.test(modules))fail("Unescaped data path in browser code");
// 3. Static hygiene & security checks (no eval, no inline on*= handlers, no raw tokens)
const html = fs.readFileSync(path.join(root, "dist/index.html"), "utf8");
for (const [label, re, text] of [
  ["eval() in dist JS", /\beval\s*\(/, distJs],
  ["new Function() in dist JS", /\bnew\s+Function\s*\(/, distJs],
  ["inline on*= handler in index.html", /\son(click|load|error|input|change)\s*=/i, html],
  ["leaked token literal", /(ghp_|github_pat_|sk-ant-|sk-proj-)/, distJs + html + modules],
]) {
  if (re.test(text)) fail(`disallowed pattern: ${label}`);
}


for(const required of ['id="app"', 'src="/drover_web.js"', 'href="/board.css"','wasm-unsafe-eval','object-src \'none\'']){
  if(!html.includes(required))fail("Missing "+required);
}
if(/<script(?! type="module" src="\/drover_web.js"><\/script>)/.test(html))fail("Unexpected script");
if(!modules.includes("fleet::SUMMARY_LABELS")||!modules.includes("EventFilter::ALL"))fail("Render shared groups and metrics");
// 7. PWA app icon + manifest: launcher artwork is separate from in-app navigation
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

// Shared visible labels are a smoke check. Behavioral cases live in event-cases.json.
const source = file => fs.readFileSync(path.join(root, file), "utf8");
const desktop = "crates/drover-desktop/src/";
const apple = "apple/Sources/DroverUI/";
const summary = ["Live lanes", "Needs you", "Queued", "Merged · 24h"];
for (const file of ["crates/drover-client/src/presentation/fleet.rs", desktop + "ui/queue.rs", apple + "Views/Components.swift"]) {
  const text = source(file);
  for (const label of summary) {
    if (!text.includes(label)) fail(file + " missing Queue metric " + label);
  }
}
const groups = ["important", "asks", "merges", "checks", "lanes", "queue"];
const filters = [
  ["GPUI", source("crates/drover-client/src/presentation/board.rs").match(/impl EventFilter \{[\s\S]+?const ALL[^=]+= \[([^\]]+)\]/)?.[1]],
  ["iOS", source(apple + "Model/BoardModel.swift").match(/var eventKinds: \[String\] \{\s*\[([^\]]+)\]/)?.[1]],
];
for (const [platform, raw] of filters) {
  const actual = raw?.toLowerCase().replaceAll("self::", "").match(/[a-z]+/g);
  const expected = platform === "iOS" ? groups : ["all", ...groups];
  if (actual?.join() !== expected.join()) fail(platform + " event filters differ from " + expected.join());
}

console.log("Drover UI checks passed, including light/dark roles and the WASM release bundle");
