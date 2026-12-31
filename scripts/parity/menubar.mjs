import assert from "node:assert/strict";
import { desktop } from "../parity.mjs";

export function check({ read }) {
  const panel=read(desktop+"ui/menubar.rs");
  assert(panel.includes("pets::pose(act, false, 0)"),"The menu bar must show still pets");
  assert.doesNotMatch(panel,/with_animation|phase_icon|beat\(|state_end/,"Nothing may move in the menu bar");
  assert.match(panel,/on_focus_lost\(window, \|this, window, cx\| window\.focus\(&this\.focus, cx\)\)/,"The menu bar panel must keep the keyboard");
  assert.deepEqual(panel.match(/self\.menu\s*[&|^]?=(?![=>])[^;,]*/g),["self.menu = !self.menu","self.menu = false"],"The menu bar menu must close through close_menu");
  assert.match(panel,/self\.menu = false;\s*window\.focus\(&self\.more, cx\);/,"The menu bar menu must close through close_menu");
}

export const cases = [
  ["ui/menubar.rs","pets::pose(act, false, 0)","pets::pose(act, true, now)",/must show still pets/],
  ["ui/menubar.rs","use ","fn spin() { self.beat(id, true) }\nuse ",/Nothing may move in the menu bar/],
  ["ui/menubar.rs","window.focus(&this.focus, cx)","cx.notify()",/must keep the keyboard/],
  ["ui/menubar.rs","self.close_menu(window, cx);\n            }","self.menu = false;\n            }",/must close through close_menu/],
  ["ui/menubar.rs","window.focus(&self.more, cx);","",/must close through close_menu/]
];
