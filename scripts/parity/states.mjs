import assert from "node:assert/strict";
import { apple, desktop, ffi, web } from "../parity.mjs";

export function check({ clients, swift }) {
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
}

export const cases = [
  ["Views/Presentation.swift",".help(Text(verbatim: signal.label))","",/must show states with/],
  ["web/parts.rs","aria-label=mark.label.clone() title=mark.label","",/must show states with/],
  ["ui/style.rs",".aria_label(tip.clone())","",/must show states with/],
  ["ui/events.rs","signal::event_row(","local_row(",/must show states with/]
];
