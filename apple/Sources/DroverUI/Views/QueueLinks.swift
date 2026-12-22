import DroverFFI
import SwiftUI

/// Each edge reads from prerequisite to dependent. Focus either end to see incoming and outgoing work.
struct QueueGraph: View {
    @Environment(\.look) private var look
    let model: BoardModel
    @State private var focus: String?

    private var all: [FfiEdge] {
        (model.snapshot.presentation?.graph ?? []).filter { edge in
            model.selectedRepo == nil || edge.repo == model.selectedRepo
        }
    }

    var body: some View {
        let edges = all.filter { e in
            focus == nil || focus == key(e.repo, e.prerequisite) || focus == key(e.repo, e.dependent)
        }
        VStack(alignment: .leading, spacing: Metrics.inline) {
            HStack {
                Text("Prerequisite → Dependent").font(.subheadline.weight(.semibold))
                Spacer()
                if focus != nil { Button("Clear") { focus = nil } }
            }
            if edges.isEmpty {
                Text("No pending dependencies").font(.footnote).foregroundStyle(look.palette.mute)
            }
            ForEach(edges, id: \.self) { edge in
                HStack {
                    node(edge.repo, edge.prerequisite)
                    Image(systemName: "arrow.right").foregroundStyle(look.palette.mute)
                    node(edge.repo, edge.dependent)
                }
            }
            if let focus, let item = model.snapshot.queue.first(where: { key($0.repo, $0.issue) == focus }) {
                Button { model.selectedQueueItem = item } label: {
                    Label(item.title ?? focus, systemImage: "arrow.up.right.square")
                        .multilineTextAlignment(.leading).font(.subheadline)
                }.foregroundStyle(look.palette.link)
            }
        }
        .onChange(of: model.selectedRepo) { focus = nil }
        .onChange(of: all) {
            if let selection = focus, !all.contains(where: {
                key($0.repo, $0.prerequisite) == selection || key($0.repo, $0.dependent) == selection
            }) { focus = nil }
        }
    }

    private func key(_ name: String, _ number: UInt64) -> String { "\(name)#\(number)" }

    private func node(_ name: String, _ number: UInt64) -> some View {
        let ref = key(name, number)
        return Button { focus = focus == ref ? nil : ref } label: {
            Text(ref).font(.footnote.weight(.medium)).foregroundStyle(look.palette.link)
                .frame(maxWidth: .infinity, minHeight: 40)
                .background(focus == ref ? look.palette.link.opacity(0.15) : look.palette.card, in: .rect(cornerRadius: 9))
        }.buttonStyle(.plain).accessibilityAddTraits(focus == ref ? .isSelected : [])
    }
}

struct QueuePulls: View {
    @Environment(\.look) private var look
    let model: BoardModel
    @State private var expanded = false
    private var rows: [FfiPullRow] {
        (model.snapshot.presentation?.pulls ?? []).filter { p in
            let matches = model.selectedRepo == nil || p.repo == model.selectedRepo
            let text = "\(p.repo) #\(p.number) \(p.title) \(p.branch)"
            return matches && (model.searchText.isEmpty || text.localizedCaseInsensitiveContains(model.searchText))
        }
    }

    var body: some View {
        if !rows.isEmpty {
            DisclosureGroup(isExpanded: $expanded) {
                ForEach(rows, id: \.self) { row in
                    PullAction(model: model, pr: row)
                }
            } label: {
                Label("Untracked & draft PRs · \(rows.count)", systemImage: FfiIcon.pull.symbol)
                    .font(.subheadline.weight(.medium)).foregroundStyle(look.palette.mute)
            }
        }
    }
}

private struct PullAction: View {
    @Environment(\.look) private var look
    let model: BoardModel
    let pr: FfiPullRow
    @State private var linking = false
    @State private var ready = false

    var body: some View {
        let ref = "\(pr.repo) PR #\(pr.number)"
        VStack(alignment: .leading, spacing: 5) {
            Text(verbatim: pr.title).font(.body.weight(.medium))
            FieldLine {
                if let url = URL(string: pr.url), ["http", "https"].contains(url.scheme), url.host != nil {
                    Link(ref, destination: url).foregroundStyle(look.palette.link)
                } else { Text(ref) }
                Text(pr.tracked ? "In queue" : "Untracked")
                if pr.draft { Text("Draft").foregroundStyle(look.palette.amber) }
                if !pr.branch.isEmpty { Text(pr.branch).font(.system(.caption, design: .monospaced)) }
            }.font(.footnote).foregroundStyle(look.palette.mute)
            if let hold = pr.hold { Text(hold).font(.footnote).foregroundStyle(look.palette.mute) }
            FieldLine {
                if let issue = pr.linkTarget {
                    Button("Link to queue · #\(issue)", systemImage: "link") { linking = true }
                        .confirmationDialog("Link \(ref) to issue #\(issue)?", isPresented: $linking, titleVisibility: .visible) {
                            Button("Link to queue") {
                                guard model.snapshot.presentation?.pulls.contains(pr) == true else { return }
                                Task { await model.enqueueIssue(repo: pr.repo, issue: issue, fromPr: pr.number) }
                            }
                        }
                }
                if pr.draft {
                    Button("Mark ready", systemImage: "checkmark") { ready = true }
                        .confirmationDialog("Mark \(ref) ready for review?", isPresented: $ready, titleVisibility: .visible) {
                            Button("Mark ready") { Task { await model.markReady(pr) } }
                        }
                }
            }.font(.subheadline).tint(look.palette.link)
        }
        .frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, Metrics.row)
        .overlay(alignment: .bottom) { Divider().overlay(look.palette.line) }
    }
}
