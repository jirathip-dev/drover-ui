import assert from "node:assert/strict";
import { apple, desktop, web } from "../parity.mjs";

export function check({ read, clients, swift, css }) {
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
  for (const use of ["toastTimeoutMs(", "toastClearsOnRecovery(", "cause: .boardRead"]) {
    assert(model.includes(use),"Swift toasts must use "+use);
  }
  assert.match(swift,/dismissTarget: CGFloat = 44\b[\s\S]*?width: Self\.dismissTarget, height: Self\.dismissTarget\)\s*\.contentShape\(Rectangle\(\)\)/,"Swift toast dismiss target");
  assert.match(css,/\.toast>button\{pointer-events:auto;/,"Web toast button must receive clicks");
  assert.match(css,/@media\(max-width:780px\)\{[^@]*\.toast>button\{min-width:44px;min-height:44px\}/,"Web toast dismiss target");
}

export const cases = [
  ["Views/JobsSheet.swift",".boardSheet(item: $model.selectedJob, model: model)",".sheet(item: $model.selectedJob)",/must use boardSheet/],
  ["Views/BoardSheet.swift","content().modifier(SheetNotice(model: model))","content()",/Swift sheets must show notices/],
  ["ui/sheets.rs","self.toast(ToastPlace::Sheet)","self.toast(ToastPlace::Board)",/GPUI sheets must show notices/],
  ["Model/BoardModel.swift","toastClearsOnRecovery(","localRule(",/Swift toasts must use toastClearsOnRecovery/],
  ["Model/BoardModel.swift","toastTimeoutMs(","localTimeout(",/Swift toasts must use toastTimeoutMs/],
  ["Views/Components.swift","dismissTarget: CGFloat = 44","dismissTarget: CGFloat = 20",/Swift toast dismiss target/],
  ["ui/mod.rs",".expire(id)",".dismiss()",/toasts must use \.expire/],
  ["web/state.rs",".recover(",".local(",/toasts must use \.recover/],
  ["dist/board.css",".toast>button{pointer-events:auto;",".toast>button{",/must receive clicks/]
];
