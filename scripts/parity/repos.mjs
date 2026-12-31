import assert from "node:assert/strict";
import { desktop, ffi, web } from "../parity.mjs";

export function check({ read, clients, swift }) {
  const model=read("apple/Sources/DroverUI/Model/BoardModel.swift");
  for (const [dir, uses] of [[web, ["RepoFilter::Active", "RepoFilter::All", "repo_view(s).notice()", ".action_scope()"]],
                             [desktop, ["RepoFilter::Active", "RepoFilter::All", "repo_view().notice()", ".action_scope()"]],
                             [ffi, ["RepoView::new(", ".action_scope()"]]]) {
    for (const use of uses) assert(clients.get(dir).includes(use),dir+" repo filter must use "+use);
  }
  assert.equal(model.match(/view\.shows\(repo: /g)?.length,5,"Swift tabs must use the shared repo filter");
  assert.match(model,/FfiRepoView\(filter: repoFilter,/,"Swift must resolve the shared repo filter");
  assert.equal(swift.match(/HiddenRepos\(model: model\)/g)?.length,3,"Swift tabs must say how many repos are hidden");
}

export const cases = [
  ["Model/BoardModel.swift","guard view.shows(repo: lane.repo)","guard lane.isLive",/shared repo filter/],
  ["Views/LanesView.swift","HiddenRepos(model: model)","EmptyView()",/how many repos are hidden/],
  ["web/shell/mod.rs","repo_view(s).notice()","local_notice(s)",/repo filter must use repo_view/]
];
