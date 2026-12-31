import assert from "node:assert/strict";

export function check({ clients, swift }) {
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
}

export const cases = [
  ["src/presentation.rs","fleet::active_check(","local_check(",/must use fleet::active_check/]
];
