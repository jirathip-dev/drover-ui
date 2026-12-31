import assert from "node:assert/strict";
import { apple, desktop, ffi, web } from "../parity.mjs";

export function check({ read, clients, swift }) {
  const model=read("apple/Sources/DroverUI/Model/BoardModel.swift");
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
  for (const [name, uses] of [
    [web+"web/lanes/mod.rs", ["testing::rows(", "testing::LABEL"]], [desktop+"ui/lanes.rs", ["testing::rows(", "testing::LABEL"]],
    [ffi+"presentation.rs", ["testing::rows(", "testing::LABEL", "testing::lanes_count("]],
    [web+"web/shell/mod.rs", ["testing::lanes_count", "testing::count_label("]], [desktop+"ui/shell.rs", ["testing::lanes_count(", "testing::count_label("]],
    [apple+"LanesView.swift", ["model.filteredTests", "testingLabel()"]], [apple+"RootView.swift", [".badge(model.lanesTabCount)", "case .lanes: model.lanesTabCount"]],
  ]) {
    const code=read(name).split("#[cfg(test)]")[0];
    for (const use of uses) assert(code.includes(use),name+" must show running checks with "+use);
    assert.doesNotMatch(code,/"testing"|checks running/i,name+" must take running checks from the shared client");
  }
  assert(model.includes("laneModel(lane: lane)")&&model.includes("($0.full ?? $0.label).localized"),"Swift lane filter must match the model's name and id");
}

export const cases = [
  ["ui/lanes.rs","LaneField::full_text","label_of",/must show the model of a lane/],
  ["web/lanes/mod.rs","title=tip","",/must show the model of a lane/],
  ["Views/LanesView.swift","laneModel(lane: lane).map(text(of:))","lane.model",/must show the model of a lane|model text from the shared client/],
  ["Model/BoardModel.swift","($0.full ?? $0.label).localized","$0.label.localized",/must match the model's name and id/],
  ["web/lanes/mod.rs","testing::rows(","local_tests(",/must show running checks/],
  ["ui/lanes.rs","testing::rows(","local_tests(",/must show running checks/],
  ["web/shell/mod.rs","testing::lanes_count","live_lanes",/must show running checks/],
  ["ui/shell.rs","testing::lanes_count(","live_lanes(",/must show running checks/],
  ["Views/RootView.swift","model.lanesTabCount","model.liveLaneCount",/must show running checks/],
  ["Views/LanesView.swift","testingLabel()",'"testing"',/must show running checks/]
];
