import assert from "node:assert/strict";
import { apple, desktop, web } from "../parity.mjs";

export function check({ clients, swift }) {
  for (const [dir, uses] of [
    [web, ["work.machine.map(badge)", "field.spoken", "machines::slot_counts(", "machines::repo_host(", "machines::issue_places(", "aria-label=on.spoken.clone()", "aria-label=on.spoken>"]],
    [desktop, ["status.machine.map(", "f.spoken", "machines::slot_counts(", "machines::repo_host(", "machines::issue_places(", ".aria_label(spoken)", ".aria_label(on.spoken)"]],
    [apple, ["status?.machine", "field.spoken", "field.spoken != nil ||", "presentation?.slots", "repoHost(provider: repo.provider)", "info?.status.machine", "accessibilityLabel(Text(verbatim: spoken))"]],
  ]) {
    const code = clients.get(dir) ?? swift;
    for (const use of uses) assert(code.includes(use),dir+" must show machines and hosts with "+use);
    assert.doesNotMatch(code,/"(?:Mini|Boat)"|"(?:Runs|Hosted) on\b/,dir+" must take machine and host text from the shared client");
  }
}

export const cases = [
  ["web/queue/mod.rs","work.machine.map(badge)","()",/must show machines and hosts/],
  ["ui/queue.rs","status.machine.map(","None::<Badge>.map(",/must show machines and hosts/],
  ["Views/LimitsSheet.swift","presentation?.slots","presentation?.pulls",/must show machines and hosts/],
  ["Views/Presentation.swift","Text(verbatim: spoken)","Text(verbatim: label)",/must show machines and hosts/],
  ["web/parts.rs","aria-label=on.spoken>",">",/must show machines and hosts/],
  ["ui/style.rs",".aria_label(on.spoken)","",/must show machines and hosts/],
  ["Views/LanesView.swift","field.spoken != nil ||","",/must show machines and hosts/],
  ["ui/lanes.rs","use ",'const HOST: &str = "Mini";\nuse ',/machine and host text from the shared client/]
];
