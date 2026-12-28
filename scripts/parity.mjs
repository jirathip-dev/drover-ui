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
  for (const field of ["activityBlocks(", ".checksRunning", ".activeRepos",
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
    [web, ["signal::event_row(", "signal::stage(", "work.signal()", "state_end(r.signal,", "aria-label=mark.label.clone() title=mark.label", "e.actor", "short_sha"]],
    [desktop, ["signal::event_row(", "signal::stage(", "status.signal()", "&item.signal", ".aria_label(tip.clone())", "Tip(tip.clone())", "ev.actor", "merged {}"]],
    [ffi, ["signal::event_row(", "signal::stage(", "v.signal()"]],
    [apple, ["eventRow(event:", "stageSignal(stage:", "status?.signal", "row?.signal", "accessibilityLabel(Text(verbatim: signal.label))", ".help(Text(verbatim: signal.label))", "event.actor", "done.mergeSha"]],
  ]) {
    const code = clients.get(dir) ?? swift;
    for (const use of uses) assert(code.includes(use),dir+" must show states with "+use);
    if (dir!==ffi) assert.doesNotMatch(code,/"(?:Checks (?:passed|failed)|Building|Fixing|In review)"/,dir+" must take state labels from the shared client");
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
  for (const [dir, uses] of [
    [web, ["field.full_text()", "field.full.clone()", "title=tip", "hit(v.full_text())"]],
    [desktop, ["f.full_text()", "f.full.clone()", "LaneField::full_text"]],
    [ffi, ["fleet::model_field("]],
    [apple, ["laneModel(lane: lane)", "field.full ??"]],
  ]) {
    const code = clients.get(dir) ?? swift;
    for (const use of uses) assert(code.includes(use),dir+" must show the model of a lane with "+use);
    assert.doesNotMatch(code,/\blane\.model(?:_name|Name)?\b(?!\.as_deref)/,dir+" must take the model text from the shared client");
  }
  const shared=clients.get(ffi);
  for (const use of ["Overview::new(", ".headline(", "pets::pose(", "Stance::read(", "pets::built_in("]) {
    assert(shared.includes(use),ffi+" must share the Fleet screen with "+use);
  }
  for (const [name, uses] of [
    [web+"web/fleet_page.rs", ["Overview::new", ".headline(link", "portrait(", "motion("]],
    [web+"web/pets.rs", ["pets::pose(", "pets::sheet_rows(", "Stance::read(", "pets::stand_in(", ".hidden()", "prefers-reduced-motion"]],
    [desktop+"ui/fleet.rs", [".headline(link", "pets::pose(", "is_window_active()", "reduce_motion()", "link == Link::Live"]],
    [desktop+"ui/pets.rs", ["pets::sheet_rows(", "Stance::read(", "pets::built_in("]],
    [apple+"FleetView.swift", ["model.overview", "overviewHeadline(", "Portrait(", "phase == .active", "!reduce", "fresh &&"]],
    [apple+"Pets.swift", ["petPose(", "petPlace(", "phase == .active", "!reduce", "model.fresh(at:"]],
    ["apple/Sources/DroverUI/Model/PetArt.swift", ["presentation?.overview", "petSheetRows(", "petStance("]],
  ]) {
    const code=read(name);
    for (const use of uses) assert(code.includes(use),name+" must show the shared Fleet screen with "+use);
    assert.doesNotMatch(code,/"(?:All good|Needs a look|Out of date|Offline|No lanes working)/,name+" must take Fleet text from the shared client");
  }
  for (const [name, use] of [
    [web+"web/queue.rs", "row_pets::queue("], [web+"web/lanes.rs", "row_pets::lane("],
    [desktop+"ui/queue.rs", "row_pets::queue("], [desktop+"ui/lanes.rs", "row_pets::lane("],
    [web+"web/pets.rs", "mark.icon()"], [desktop+"ui/fleet.rs", "self.mark(mark)"], [apple+"Pets.swift", "markLook(mark: mark)"],
    [apple+"QueueView.swift", "RowPet(model: model, pet: model.pet(for: entry))"], [apple+"LanesView.swift", "RowPet(model: model, pet: model.pet(for: lane))"],
  ]) assert(read(name).includes(use),name+" rows must show the shared pet with "+use);
  for (const [name, uses] of [
    [web+"web/lanes.rs", ["testing::rows(", "testing::LABEL"]], [desktop+"ui/lanes.rs", ["testing::rows(", "testing::LABEL"]],
    [ffi+"presentation.rs", ["testing::rows(", "testing::LABEL", "testing::lanes_count("]],
    [web+"web/mod.rs", ["testing::lanes_count", "testing::count_label("]], [desktop+"ui/shell.rs", ["testing::lanes_count(", "testing::count_label("]],
    [apple+"LanesView.swift", ["model.filteredTests", "testingLabel()"]], [apple+"RootView.swift", [".badge(model.lanesTabCount)", "case .lanes: model.lanesTabCount"]],
  ]) {
    const code=read(name).split("#[cfg(test)]")[0];
    for (const use of uses) assert(code.includes(use),name+" must show running checks with "+use);
    assert.doesNotMatch(code,/"testing"|checks running/i,name+" must take running checks from the shared client");
  }
  const faces=read("apple/Sources/DroverUI/Surfaces/FleetViews.swift")+read("apple/App/DroverWidgets/DroverWidgets.swift");
  for (const use of ["fleetPicture(", "fleetWatchGlance(", "glance.needs", "glance.stale", "pet.icon.symbol", ".widgetAccentedRenderingMode(.fullColor)"]) {
    assert(faces.includes(use),"widgets must show the shared pets with "+use);
  }
  assert.doesNotMatch(faces,/\bdisk/i,"widgets must not show disk");
  assert.doesNotMatch(faces,/TimelineView|petSheet\(/,"widgets must show still pictures only");
  for (const [names, uses] of [
    [[web+"web/pets_page.rs"], ["PetSettings::new", ".removal(", ".agent(", ".text()", "pet_file::read(", "words::MADE_BY_OTHERS"]],
    [[desktop+"model/pets.rs", desktop+"ui/sheets/pets.rs"], ["PetSettings::new", ".removal(", ".agent(", ".text()", "pet_file::read(", "words::MADE_BY_OTHERS"]],
    [[ffi+"presentation.rs", ffi+"pet_settings.rs"], ["PetSettings::new", ".removal(", ".agent(", ".text()", "pet_file::read(", "words::MADE_BY_OTHERS"]],
    [[apple+"PetsView.swift", apple+"SettingsSheet.swift", "apple/Sources/DroverUI/Model/PetChoice.swift"],
      ["presentation?.pets", "model.petSettings != nil", "petRemoval(", "petAgent(", "petOfferText(", "readPetFile(", "words.madeByOthers"]],
  ]) {
    const code=names.map(name=>read(name)).join("\n");
    for (const use of uses) assert(code.includes(use),names[0]+" must share the Pets part of Settings with "+use);
    assert.doesNotMatch(code,/"(?:Clawd|Codex|Dewey|Added pets|Pick an agent|Keep it|Add this pet)/,names[0]+" must take pet words from the shared client");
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
  assert(model.includes("laneModel(lane: lane)")&&model.includes("($0.full ?? $0.label).localized"),"Swift lane filter must match the model's name and id");
  assert.equal(model.match(/view\.shows\(repo: /g)?.length,5,"Swift tabs must use the shared repo filter");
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
  const panel=read(desktop+"ui/menubar.rs");
  assert(panel.includes("pets::pose(act, false, 0)"),"The menu bar must show still pets");
  assert.doesNotMatch(panel,/with_animation|phase_icon|beat\(|state_end/,"Nothing may move in the menu bar");
  assert.match(panel,/on_focus_lost\(window, \|this, window, cx\| window\.focus\(&this\.focus, cx\)\)/,"The menu bar panel must keep the keyboard");
  assert.deepEqual(panel.match(/self\.menu\s*[&|^]?=(?![=>])[^;,]*/g),["self.menu = !self.menu","self.menu = false"],"The menu bar menu must close through close_menu");
  assert.match(panel,/self\.menu = false;\s*window\.focus\(&self\.more, cx\);/,"The menu bar menu must close through close_menu");
  const amber = {
    [desktop]: {"ui/fleet.rs":3, "ui/queue.rs":1, "ui/shell.rs":4, "ui/sheets/issue.rs":1, "ui/style.rs":2, "ui/menubar.rs":1},
    [web]: {"web/asks.rs":2, "web/fleet_page.rs":2, "web/mod.rs":3, "web/queue.rs":1},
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
  const queue=read(apple+"QueueLinks.swift");
  assert.match(queue,/ForEach\(QueueCard\.group\([^)]*\)\) \{[\s\S]*?ForEach\(card\.rows\) \{ row\(\$0, last: \$0\.id == /,"Swift Queue rows must keep the ID of their issue");
  assert.doesNotMatch(queue,/id: \\\.(?:self|lowerBound|offset|0)\b(?!\) \{ row in\s*PullAction)/,"Swift Queue rows must keep the ID of their issue");
  for(const [dir,code] of [[web,browser],[desktop,gp],[apple,swift]]) {
    assert.doesNotMatch(code,/(?:\.child\(|\.navigationTitle\(|<h1>\s*)"drover"|class="(?:wordmark|brand|app-logo)"/i,dir+" repeats the launcher in the app");
  }
}
