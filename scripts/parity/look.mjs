import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import { design } from "../design.mjs";
import { apple, desktop, rust, web } from "../parity.mjs";

export function check({ read, clients, swift, css, gp, browser }) {
  const constants=read(rust);
  const {space,activity}=design;
  for(const [name, property, expected] of [
    ["INLINE_SPACE","inline",space.inline], ["ROW_SPACE","row",space.row], ["SHEET_SPACE","sheet",space.sheet],
    ["STALE_SECONDS","staleSeconds",activity.staleSeconds], ["BAR_CYCLE_MS","cycleMilliseconds",activity.cycleMs],
  ]) {
    const literal = key => new RegExp("\\b"+key+":\\s*\\w+\\s*=\\s*([\\d.]+)");
    assert.equal(Number(constants.match(literal(name))?.[1]),expected,"Rust "+name);
    assert.equal(Number(swift.match(literal(property))?.[1]),expected,"Swift "+property);
    if (name==="BAR_CYCLE_MS") {
      assert(read("crates/drover-presentation/src/work.rs").includes("fleet::BAR_CYCLE_MS"),"Shared wave cycle");
      assert(clients.get(desktop).includes("from_millis(phase.cycle_ms)"),"Unused GPUI wave cycle");
    } else assert(clients.get(desktop).includes("fleet::"+name), "Unused GPUI "+name);
    assert(swift.includes("Metrics."+property), "Unused Swift "+property);
  }
  assert.match(gp,/cx\.reduce_motion\(\)/);
  assert.match(swift,/\.accessibilityReduceMotion/);
  assert.match(css,/@media\(prefers-reduced-motion:no-preference\)\{\.activity i\{animation:working var\(--bar-cycle\)/);
  assert.equal(browser.match(/class="activity"[^>]*>(.*?)<\/span>/)?.[1].match(/<i\s*\/>/g)?.length,activity.bars,"Web bars");
  assert.equal(Number(swift.match(/ForEach\(0\.\.<(\d+), id: \\\.self\) \{ i in\s*Capsule\(\)/)?.[1]),activity.bars,"Swift bars");
  assert.equal(gp.match(/\[(0\.0_f32,[\d.,\s]+)\]\s*\.into_iter\(\)/)?.[1].split(",").length,activity.bars,"GPUI bars");
  assert.match(css,/\.phase-icon\.moving\{animation:phase-work /);
  const inks = {role:["purple","purple"], model:["cyan","cyan"], muted:["mute","mute"],
    success:["ok","green"], need:["need","need"], text:["fg","foreground"], reference:["link","link"], error:["bad","red"]};
  for(const [token,role] of Object.entries(design.syntax)){
    const [rustInk,swiftInk]=inks[role];
    const selectors=[...css.matchAll(/([^{}]+)\{color:var\(--(\w+)\)/g)];
    assert(selectors.some(([,names,ink])=>ink===role && names.trim().split(",").includes("."+token)),"CSS "+token+" expects "+role);
    if (["patch","success","error"].includes(token)) continue;
    const quoted='"'+token+'"';
    assert(gp.split("\n").some(line=>line.includes(quoted)&&line.includes("=> hsla(p."+rustInk+")")),"GPUI "+token+" expects "+role);
    assert(swift.split("\n").some(line=>line.includes(quoted)&&line.includes(": colors."+swiftInk)),"Swift "+token+" expects "+role);
  }
  const amber = {
    [desktop]: {"ui/fleet.rs":3, "ui/queue.rs":1, "ui/shell.rs":4, "ui/sheets/issue.rs":1, "ui/style.rs":2, "ui/menubar.rs":1},
    [web]: {"web/asks/mod.rs":2, "web/fleet_page/mod.rs":2, "web/parts.rs":2, "web/queue/mod.rs":1, "web/shell/mod.rs":1},
    [apple]: {"AskViews.swift":2, "Components.swift":1, "FleetView.swift":5, "IssueDetailSheet.swift":1, "Presentation.swift":2, "RootView.swift":2, "RowActions.swift":3},
  };
  for (const [dir, allowed] of Object.entries(amber)) {
    const used={};
    for (const name of readdirSync(dir,{recursive:true})) {
      if (!/\.(rs|swift)$/.test(name) || /tests?[/.]/.test(name)) continue;
      const count=read(dir+name).match(/Tone::Need\b|"need"|(?<!case )\.need\b/g)?.length;
      if (count) used[name]=count;
    }
    assert.deepEqual(used,allowed,dir+" must use amber only for what needs you");
  }
  assert.deepEqual([...css.matchAll(/([^{}\n]+)\{[^{}]*var\(--need\)/g)].map(rule=>rule[1]),[".need"],"CSS must use amber only for what needs you");
  assert.match(browser,/bar\.scrolled\(/,"Web tab bar must use the shared rule");
  assert.match(gp,/self\.tab_bar\.scrolled\(/,"GPUI tab bar must use the shared rule");
  assert.match(swift,/\.tabBarMinimizeBehavior\(\.onScrollDown\)/,"Swift tab bar must shrink");
  for (const name of ["FleetView","QueueLinks","QueueView","LanesView","EventsView"]) {
    assert.match(read(apple+name+".swift"),/\.softCard\(look\)/,name+" rows must sit in soft cards");
  }
  for(const [dir,code] of [[web,browser],[desktop,gp],[apple,swift]]) {
    assert.doesNotMatch(code,/(?:\.child\(|\.navigationTitle\(|<h1>\s*)"drover"|class="(?:wordmark|brand|app-logo)"/i,dir+" repeats the launcher in the app");
  }
}

export const cases = [
  ["Views/Presentation.swift","sheet: CGFloat = 16","sheet: CGFloat = 8",/Swift sheet/],
  ["Views/ActivityText.swift",'case "keyword": colors.purple','case "keyword": colors.link',/Swift keyword/],
  ["ui/activity.rs",'"type" => hsla(p.cyan)','"type" => hsla(p.fg)',/GPUI type/],
  ["web/parts.rs","<i/><i/><i/>","<i/>",/Web bars/],
  ["ui/shell.rs","use ",'.child("drover")\nuse ',/repeats the launcher/],
  ["dist/board.css",".need{color:var(--need)}",".need,.stale{color:var(--need)}",/amber only for what needs you/],
  ["ui/shell.rs","use ","const LOW: Tone = Tone::Need;\nuse ",/amber only for what needs you/],
  ["web/parts.rs","use ","const LOW: Tone = Tone::Need;\nuse ",/amber only for what needs you/],
  ["Views/LimitsSheet.swift","import ","let low = Tone.need\nimport ",/amber only for what needs you/],
  ["web/shell/mod.rs","bar.scrolled(","local_bar(",/tab bar must use the shared rule/],
  ["ui/mod.rs","self.tab_bar.scrolled(","local_bar(",/tab bar must use the shared rule/],
  ["Views/RootView.swift",".tabBarMinimizeBehavior(.onScrollDown)","",/tab bar must shrink/],
  ["Views/EventsView.swift",".softCard(look)","",/rows must sit in soft cards/]
];
