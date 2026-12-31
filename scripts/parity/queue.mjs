import assert from "node:assert/strict";
import { apple, desktop, ffi, web } from "../parity.mjs";

export function check({ read, clients, swift, gp, browser }) {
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
  for (const [dir,code] of clients) {
    for (const call of ["rails::layout(", "work::queue_status(", "work::checks("]) {
      assert(code.includes(call),dir+" must use "+call);
    }
  }
  for (const name of [desktop+"ui/queue.rs", web+"web/queue/mod.rs"]) {
    assert(read(name).includes("bundles::row_status("),name+" must use bundles::row_status");
  }
  assert.match(swift,/queueRails\(/);
  assert.match(swift,/\.phase\.tone/);
  assert.match(swift,/\.detailOnly/);
  assert.match(gp,/\.detail_only/);
  assert.match(browser,/\.detail_only/);
  const queue=read(apple+"QueueLinks.swift");
  assert.match(queue,/ForEach\(QueueCard\.group\([^)]*\)\) \{[\s\S]*?ForEach\(card\.rows\) \{ row\(\$0, last: \$0\.id == /,"Swift Queue rows must keep the ID of their issue");
  assert.doesNotMatch(queue,/id: \\\.(?:self|lowerBound|offset|0)\b(?!\) \{ row in\s*PullAction)/,"Swift Queue rows must keep the ID of their issue");
}

export const cases = [
  ["Views/QueueLinks.swift","queueRails(","legacyPairs(",/queueRails/],
  ["web/queue/mod.rs","bundles::row_status(","local_queue(",/bundles::row_status/],
  ["web/issue/mod.rs","work::checks(","other_checks(",/work::checks/],
  ["web/queue/mod.rs","aria-label=move||heading().spoken","",/must show bundles/],
  ["ui/queue.rs",".aria_label(heading.spoken)","",/must show bundles/],
  ["ui/queue.rs","why.note","String::new()",/must show bundles/],
  ["src/bundles.rs","rails::arrange(","local_order(",/must show bundles/],
  ["Views/QueueLinks.swift","queueLines(","localLines(",/must show bundles/],
  ["Views/QueueLinks.swift","Text(verbatim: heading.spoken)","Text(verbatim: heading.label)",/must show bundles/],
  ["Views/QueueView.swift","ui?.aloneNote","ui?.waitReason",/must show bundles/],
  ["web/queue/mod.rs","use ",'const NAME: &str = "Bundle of";\nuse ',/bundle text from the shared client/],
  ["ui/queue.rs","use ",'const NAME: &str = "in a batch";\nuse ',/bundle text from the shared client/],
  ["Views/QueueLinks.swift","ForEach(card.rows) { row($0, last: $0.id ==","ForEach(card.rows.indices, id: \\.self) { row(card.rows[$0], last: $0 ==",/keep the ID of their issue/],
  ["Views/QueueLinks.swift","ForEach(QueueCard.group(rows, rails))","ForEach(Array(QueueCard.group(rows, rails).enumerated()), id: \\.offset)",/keep the ID of their issue/]
];
