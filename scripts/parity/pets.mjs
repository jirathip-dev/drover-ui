import assert from "node:assert/strict";
import { apple, desktop, ffi, web } from "../parity.mjs";

export function check({ read, clients }) {
  const shared=clients.get(ffi);
  for (const use of ["Overview::new(", ".headline(", "pets::pose(", "Stance::read(", "pets::built_in("]) {
    assert(shared.includes(use),ffi+" must share the Fleet screen with "+use);
  }
  for (const [name, uses] of [
    [web+"web/fleet_page/mod.rs", ["Overview::new", ".headline(link", "portrait(", "motion("]],
    [web+"web/pets/mod.rs", ["pets::pose(", "pets::sheet_rows(", "Stance::read(", "pets::stand_in(", ".hidden()", "prefers-reduced-motion"]],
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
    [web+"web/queue/mod.rs", "row_pets::queue("], [web+"web/lanes/mod.rs", "row_pets::lane("],
    [desktop+"ui/queue.rs", "row_pets::queue("], [desktop+"ui/lanes.rs", "row_pets::lane("],
    [web+"web/pets/mod.rs", "mark.icon()"], [desktop+"ui/fleet.rs", "self.mark(mark)"], [apple+"Pets.swift", "markLook(mark: mark)"],
    [apple+"QueueView.swift", "RowPet(model: model, pet: model.pet(for: entry))"], [apple+"LanesView.swift", "RowPet(model: model, pet: model.pet(for: lane))"],
  ]) assert(read(name).includes(use),name+" rows must show the shared pet with "+use);
  const faces=read("apple/Sources/DroverUI/Surfaces/FleetViews.swift")+read("apple/App/DroverWidgets/DroverWidgets.swift");
  for (const use of ["fleetPicture(", "fleetWatchGlance(", "glance.needs", "glance.stale", "pet.icon.symbol", ".widgetAccentedRenderingMode(.fullColor)"]) {
    assert(faces.includes(use),"widgets must show the shared pets with "+use);
  }
  assert.doesNotMatch(faces,/\bdisk/i,"widgets must not show disk");
  assert.doesNotMatch(faces,/TimelineView|petSheet\(/,"widgets must show still pictures only");
  for (const [names, uses] of [
    [[web+"web/pets_page/mod.rs"], ["PetSettings::new", ".removal(", ".agent(", ".text()", "pet_file::read(", "words::MADE_BY_OTHERS"]],
    [[desktop+"model/pets.rs", desktop+"ui/sheets/pets.rs"], ["PetSettings::new", ".removal(", ".agent(", ".text()", "pet_file::read(", "words::MADE_BY_OTHERS"]],
    [[ffi+"presentation.rs", ffi+"pet_settings.rs"], ["PetSettings::new", ".removal(", ".agent(", ".text()", "pet_file::read(", "words::MADE_BY_OTHERS"]],
    [[apple+"PetsView.swift", apple+"SettingsSheet.swift", "apple/Sources/DroverUI/Model/PetChoice.swift"],
      ["presentation?.pets", "model.petSettings != nil", "petRemoval(", "petAgent(", "petOfferText(", "readPetFile(", "words.madeByOthers"]],
  ]) {
    const code=names.map(name=>read(name)).join("\n");
    for (const use of uses) assert(code.includes(use),names[0]+" must share the Pets part of Settings with "+use);
    assert.doesNotMatch(code,/"(?:Clawd|Codex|Dewey|Added pets|Pick an agent|Keep it|Add this pet)/,names[0]+" must take pet words from the shared client");
  }
}

export const cases = [
  ["web/pets/mod.rs","prefers-reduced-motion","prefers-contrast",/must show the shared Fleet screen/],
  ["ui/fleet.rs","window.is_window_active()","true",/must show the shared Fleet screen/],
  ["ui/fleet.rs","screen.headline(link","local_headline(link",/must show the shared Fleet screen/],
  ["Views/Pets.swift","petPose(","localPose(",/must show the shared Fleet screen/],
  ["Views/FleetView.swift","fresh && !reduce","!reduce",/must show the shared Fleet screen/],
  ["web/queue/mod.rs","row_pets::queue(","local_pet(",/must show the shared pet/],
  ["ui/lanes.rs","row_pets::lane(","local_pet(",/must show the shared pet/],
  ["web/pets/mod.rs","mark.icon()","Icon::Pause",/must show the shared pet/],
  ["ui/fleet.rs","self.mark(mark)","div()",/must show the shared pet/],
  ["Views/Pets.swift","markLook(mark: mark)","localLook(mark)",/must show the shared pet/],
  ["Views/LanesView.swift","RowPet(model: model, pet: model.pet(for: lane))","",/must show the shared pet/],
  ["Surfaces/FleetViews.swift","pet.icon.symbol","local.symbol",/widgets must show the shared pets/],
  ["DroverWidgets.swift","What needs you, and the lanes at work.","What needs you and free disk.",/must not show disk/],
  ["Views/FleetView.swift","import SwiftUI",'import SwiftUI\nlet good = "All good"',/Fleet text from the shared client/],
  ["web/pets_page/mod.rs","pet_file::read(","local_read(",/must share the Pets part/],
  ["ui/sheets/pets.rs",".text()",".words()",/must share the Pets part/],
  ["Views/SettingsSheet.swift","model.petSettings != nil","true",/must share the Pets part/],
  ["Views/PetsView.swift","petRemoval(","localRemoval(",/must share the Pets part/],
  ["Views/PetsView.swift","import SwiftUI",'import SwiftUI\nlet name = "Clawd"',/pet words from the shared client/]
];
