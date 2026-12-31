// These checks catch disconnected adapters. Rust fixtures exercise the decisions themselves.
// Each file in scripts/parity holds one feature's checks with the edits they must reject. A new feature adds a file.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";

export const rust = "crates/drover-presentation/src/fleet.rs";
export const desktop = "crates/drover-desktop/src/";
export const apple = "apple/Sources/DroverUI/Views/";
export const web = "crates/drover-web/src/";
export const ffi = "crates/drover-ffi/src/";
const source = name => readFileSync(name, "utf8");

const features = new URL("parity/", import.meta.url);
const load = () => Promise.all(readdirSync(features).filter(name => name.endsWith(".mjs")).sort().map(async name => {
  const {check, cases} = await import(new URL(name, features));
  assert(check && cases?.length, name+" must export check and cases");
  return {check, cases};
}));

export async function adapters() {
  const loaded = await load();
  const checkAdapters = (read = source) => {
    const files = (dir, ext) => readdirSync(dir, {recursive:true})
      .filter(name => name.endsWith(ext) && !/\/?tests[/.]/.test(name))
      .map(name => read(dir+name)).join("\n").replace(/^\s*\/\/.*$/gm, "");
    const css = read("dist/board.css");
    const swift = files(apple, ".swift");
    const clients = new Map([[web,files(web,".rs")],[desktop,files(desktop,".rs")],[ffi,files(ffi,".rs")]]);
    const context = {read, clients, swift, css, gp:clients.get(desktop), browser:clients.get(web)};
    for (const {check} of loaded) check(context);
  };
  return {checkAdapters, cases: loaded.flatMap(feature => feature.cases)};
}
