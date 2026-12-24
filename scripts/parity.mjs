// These checks catch disconnected adapters. Rust fixtures exercise the decisions themselves.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { design } from "./design.mjs";

const rust = "crates/drover-presentation/src/fleet.rs";
const desktop = "crates/drover-desktop/src/";
const apple = "apple/Sources/DroverUI/Views/";
const web = "crates/drover-web/src/";
const ffi = "crates/drover-ffi/src/";
const source = name => readFileSync(name, "utf8");

export function checkAdapters(read = source) {
  const files = (dir, ext) => readdirSync(dir, {recursive:true})
    .filter(name => name.endsWith(ext) && !/\/?tests[/.]/.test(name))
    .map(name => read(dir+name)).join("\n").replace(/^\s*\/\/.*$/gm, "");
  const css = read("dist/board.css");
  const swift = files(apple, ".swift");
  const clients = new Map([[web,files(web,".rs")],[desktop,files(desktop,".rs")],[ffi,files(ffi,".rs")]]);
  for (const [dir, code] of clients) {
    for (const fn of ["has_work", "summary", "blocked_count", "pr_wait", "pull_rows", "edges", "dependencies",
                      "lane_row", "active_check"]) {
      assert(code.includes("fleet::"+fn+"("),dir+" must use fleet::"+fn);
    }
    assert.match(code,/transcript::(parse\(|\{[^}]*\bparse\b)/,dir+" must use the shared transcript parser");
  }
  for (const field of ["activityBlocks(", "eventTone(", ".checksRunning", ".activeRepos",
                       "presentation?.graph", "presentation?.pulls", "presentation?.lanes"]) {
    assert(swift.includes(field), "Swift missing "+field);
  }
  for (const [dir, uses] of [
    [web, ["work.machine.map(badge)", "field.spoken", "machines::slot_counts(", "machines::repo_host(", "machines::issue_places(", "aria-label=on.spoken.clone()", "aria-label=on.spoken>"]],
    [desktop, ["status.machine.map(", "f.spoken", "machines::slot_counts(", "machines::repo_host(", "machines::issue_places(", ".aria_label(spoken)", ".aria_label(on.spoken)"]],
    [apple, ["status?.machine", "field.spoken", "field.spoken != nil ||", "presentation?.slots", "repoHost(provider: repo.provider)", "info?.status.machine", "accessibilityLabel(Text(verbatim: spoken))"]],
  ]) {
    const code = clients.get(dir) ?? swift;
    for (const use of uses) assert(code.includes(use),dir+" must show machines and hosts with "+use);
    assert.doesNotMatch(code,/"(?:Mini|Boat)"|"(?:Runs|Hosted) on\b/,dir+" must take machine and host text from the shared client");
  }
  for (const [dir, uses] of [
    [web, ["QueueLine::Bundle", "bundles::row_status(", "bundles::alone(", "bundles::companions(", "bundles::detail_wait(", ".heading(shown", "aria-label=move||heading().spoken", "why.note", "why.reason"]],
    [desktop, ["QueueLine::Bundle", "bundles::row_status(", "bundles::alone(", "bundles::companions(", "bundles::detail_wait(", ".heading(shown", ".aria_label(heading.spoken)", ".aria_label(text)", "why.note", "why.reason"]],
    [ffi, ["rails::arrange(", "bundles::row_status(", "bundles::alone(", "bundles::companions(", "bundles::detail_wait(", ".heading(shown"]],
    [apple, ["queueLines(", "bundleHeading(", "ui?.rowStatus", "ui?.aloneNote", "ui?.aloneReason", "ui?.companions", "Text(verbatim: heading.spoken)", "accessibilityAddTraits(.isHeader)"]],
  ]) {
    const code = clients.get(dir) ?? swift;
    for (const use of uses) assert(code.includes(use),dir+" must show bundles with "+use);
    if (dir!==ffi) assert.doesNotMatch(code,/"Bundle of|"Checks alone|"[^"\n]*\bbatch(?:es)?\b[^"\n]*"/i,dir+" must take bundle text from the shared client");
  }
  const sheets=read(apple+"BoardSheet.swift");
  assert.equal(swift.match(/\.sheet\(|(?<![\w.])sheet\((item|isPresented)|\.fullScreenCover\(/g)?.length,2,"Swift sheets must use boardSheet");
  assert.equal(sheets.match(/\.modifier\(SheetNotice\(model: model\)\)/g)?.length,2,"Swift sheets must show notices");
  assert(clients.get(desktop).includes("self.toast(ToastPlace::Sheet)"),"GPUI sheets must show notices");
  const model=read("apple/Sources/DroverUI/Model/BoardModel.swift");
  for (const dir of [web, desktop]) {
    for (const use of ["ToastSlot", ".expire(", ".recover(", "ToastCause::BoardRead"]) {
      assert(clients.get(dir).includes(use),dir+" toasts must use "+use);
    }
  }
  for (const [dir, uses] of [[web, ["RepoFilter::Active", "RepoFilter::All", "repo_view(s).notice()", ".action_scope()"]],
                             [desktop, ["RepoFilter::Active", "RepoFilter::All", "repo_view().notice()", ".action_scope()"]],
                             [ffi, ["RepoView::new(", ".action_scope()"]]]) {
    for (const use of uses) assert(clients.get(dir).includes(use),dir+" repo filter must use "+use);
  }
  assert.equal(model.match(/view\.shows\(repo: /g)?.length,4,"Swift tabs must use the shared repo filter");
  assert.match(model,/FfiRepoView\(filter: repoFilter,/,"Swift must resolve the shared repo filter");
  assert.equal(swift.match(/HiddenRepos\(model: model\)/g)?.length,3,"Swift tabs must say how many repos are hidden");
  for (const use of ["toastTimeoutMs(", "toastClearsOnRecovery(", "cause: .boardRead"]) {
    assert(model.includes(use),"Swift toasts must use "+use);
  }
  assert.match(swift,/dismissTarget: CGFloat = 44\b[\s\S]*?width: Self\.dismissTarget, height: Self\.dismissTarget\)\s*\.contentShape\(Rectangle\(\)\)/,"Swift toast dismiss target");
  assert.match(css,/\.toast>button\{pointer-events:auto;/,"Web toast button must receive clicks");
  assert.match(css,/@media\(max-width:780px\)\{[^@]*\.toast>button\{min-width:44px;min-height:44px\}/,"Web toast dismiss target");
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

  const gp=clients.get(desktop);
  const browser=clients.get(web);
  assert.match(gp,/cx\.reduce_motion\(\)/);
  assert.match(swift,/\.accessibilityReduceMotion/);
  assert.match(css,/@media\(prefers-reduced-motion:no-preference\)\{\.activity i\{animation:working var\(--bar-cycle\)/);
  assert.equal(browser.match(/class="activity"[^>]*>(.*?)<\/span>/)?.[1].match(/<i\s*\/>/g)?.length,activity.bars,"Web bars");
  assert.equal(Number(swift.match(/ForEach\(0\.\.<(\d+), id: \\\.self\) \{ i in\s*Capsule\(\)/)?.[1]),activity.bars,"Swift bars");
  assert.equal(gp.match(/\[(0\.0_f32,[\d.,\s]+)\]\s*\.into_iter\(\)/)?.[1].split(",").length,activity.bars,"GPUI bars");
  for (const [dir,code] of clients) {
    for (const call of ["rails::layout(", "work::queue_status(", "work::checks("]) {
      assert(code.includes(call),dir+" must use "+call);
    }
  }
  for (const name of [desktop+"ui/queue.rs", web+"web/queue.rs"]) {
    assert(read(name).includes("bundles::row_status("),name+" must use bundles::row_status");
  }
  assert.match(swift,/queueRails\(/);
  assert.match(swift,/\.phase\.tone/);
  assert.match(swift,/\.detailOnly/);
  assert.match(gp,/\.detail_only/);
  assert.match(browser,/\.detail_only/);
  assert.match(css,/\.phase-icon\.moving\{animation:phase-work /);
  const inks = {role:["purple","purple"], model:["cyan","cyan"], muted:["mute","mute"],
    success:["ok","green"], warning:["warn","amber"], reference:["link","link"], error:["bad","red"]};
  for(const [token,role] of Object.entries(design.syntax)){
    const [rustInk,swiftInk]=inks[role];
    const selectors=[...css.matchAll(/([^{}]+)\{color:var\(--(\w+)\)/g)];
    assert(selectors.some(([,names,ink])=>ink===role && names.trim().split(",").includes("."+token)),"CSS "+token+" expects "+role);
    if (["patch","success","error"].includes(token)) continue;
    const quoted='"'+token+'"';
    assert(gp.split("\n").some(line=>line.includes(quoted)&&line.includes("=> hsla(p."+rustInk+")")),"GPUI "+token+" expects "+role);
    assert(swift.split("\n").some(line=>line.includes(quoted)&&line.includes(": colors."+swiftInk)),"Swift "+token+" expects "+role);
  }
  for(const [dir,code] of [[web,browser],[desktop,gp],[apple,swift]]) {
    assert.doesNotMatch(code,/(?:\.child\(|\.navigationTitle\(|<h1>\s*)"drover"|class="(?:wordmark|brand|app-logo)"/i,dir+" repeats the launcher in the app");
  }
}
