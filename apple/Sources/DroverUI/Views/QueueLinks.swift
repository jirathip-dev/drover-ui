import DroverFFI
import SwiftUI

struct QueueRows: View {
    @Environment(\.look) private var look
    @Environment(\.horizontalSizeClass) private var sizeClass
    let entries: [FfiQueueEntry]
    let model: BoardModel
    let groupEpics: Bool
    let graph: Bool
    @State private var focus: String?
    @State private var folded: Set<String> = []

    private enum Line {
        case section(String, Int)
        case epic(String, Int, String)
        case issue(FfiQueueEntry)
        var key: String {
            if case let .issue(entry) = self { entry.id } else { "" }
        }
        var id: String {
            switch self {
            case .section(let name, _): "section-" + name
            case .epic(_, _, let id): id
            case .issue(let entry): entry.id
            }
        }
    }

    private var lines: [Line] {
        let labels = groupEpics ? model.epicNames : [:]
        let active = Set((model.snapshot.presentation?.entries ?? []).filter(\.inProgress).map { "\($0.repo)#\($0.issue)" })
        let sections = Dictionary(grouping: entries) { active.contains($0.id) }
        var result: [Line] = []
        for current in [true, false] {
            guard var rows = sections[current] else { continue }
            let name = current ? "In progress" : "Queued"
            result.append(.section(name, rows.count))
            if !current { rows.sort { $0.position < $1.position } }
            let groups = Dictionary(grouping: rows) { labels[$0.id] ?? "" }
            var seen: Set<String> = []
            for row in rows {
                guard let slug = labels[row.id], let items = groups[slug] else {
                    result.append(.issue(row))
                    continue
                }
                guard seen.insert(slug).inserted else { continue }
                result.append(.epic(slug, items.count, name + "-" + slug))
                if !folded.contains(slug) { result.append(contentsOf: items.map(Line.issue)) }
            }
        }
        return result
    }

    var body: some View {
        let rows = lines
        let keys = rows.map(\.key)
        let rails = queueRails(keys: keys, edges: graph ? model.snapshot.presentation?.graph ?? [] : [],
                               focus: focus, compact: sizeClass == .compact)
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(zip(rows, rails)), id: \.0.id) { line, rail in
                content(line)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.trailing, CGFloat(rail.width))
                    .background(rail.focused ? look.palette.link.opacity(0.09) : Color.clear)
                    .overlay(alignment: .trailing) {
                        if rail.width > 0 {
                            DependencyRail(rail: rail, key: line.key) { focus = rail.focused ? nil : line.key }
                        }
                    }
            }
        }
        .onChange(of: keys) { focus = nil }
        .onChange(of: graph) { focus = nil }
    }

    @ViewBuilder private func content(_ line: Line) -> some View {
        switch line {
        case .section(let name, let count):
            Text("\(name) · \(count)").font(.subheadline.weight(.medium))
                .foregroundStyle(look.palette.mute).padding(.vertical, Metrics.inline).accessibilityAddTraits(.isHeader)
        case .epic(let slug, let count, _):
            Button {
                if !folded.insert(slug).inserted { folded.remove(slug) }
            } label: {
                Label("\(slug) · \(model.epicProgressLabel(slug, visible: count))", systemImage: folded.contains(slug) ? "chevron.right" : "chevron.down")
                    .font(.subheadline.weight(.medium)).foregroundStyle(look.palette.purple).frame(minHeight: 44)
            }
        case .issue(let entry):
            QueueRowCard(entry: entry, model: model)
        }
    }
}

private struct DependencyRail: View {
    @Environment(\.look) private var look
    let rail: FfiRailRow
    let key: String
    let toggle: () -> Void

    var body: some View {
        let palette = look.palette
        Canvas { context, size in
            let y = size.height / 2
            for track in rail.tracks {
                let x = CGFloat(track.x)
                var path = Path()
                if track.stroke == .through || track.stroke == .fork {
                    path.move(to: CGPoint(x: x, y: 0))
                    path.addLine(to: CGPoint(x: x, y: size.height))
                    if track.stroke == .fork {
                        path.move(to: CGPoint(x: 7, y: y))
                        path.addLine(to: CGPoint(x: x, y: y))
                    }
                } else {
                    let up = track.stroke == .up
                    path.move(to: CGPoint(x: 7, y: y))
                    path.addLine(to: CGPoint(x: x - 5, y: y))
                    path.addQuadCurve(to: CGPoint(x: x, y: y + (up ? -5 : 5)), control: CGPoint(x: x, y: y))
                    path.addLine(to: CGPoint(x: x, y: up ? 0 : size.height))
                }
                context.stroke(path, with: .color(track.tone.color(palette).opacity(track.dim ? 0.16 : 0.65)), lineWidth: 1.5)
            }
            if rail.node {
                let dot = Path(ellipseIn: CGRect(x: 3, y: y - 4, width: 8, height: 8))
                context.fill(dot, with: .color(rail.focused ? palette.link : rail.blocked ? palette.background : palette.mute))
                if rail.blocked { context.stroke(dot, with: .color(palette.amber), lineWidth: 1.6) }
            }
        }
        .frame(width: CGFloat(rail.width))
        .accessibilityHidden(true)
        .overlay {
            if rail.node {
                Button(action: toggle) { Color.clear.contentShape(Rectangle()) }
                    .buttonStyle(.plain).accessibilityLabel("Highlight dependencies of \(key)")
                    .accessibilityAddTraits(rail.focused ? .isSelected : [])
            }
        }
    }
}

struct QueuePulls: View {
    @Environment(\.look) private var look
    let model: BoardModel
    @State private var expanded = false
    private var rows: [FfiPullRow] {
        let view = model.repoView
        return (model.snapshot.presentation?.pulls ?? []).filter { p in
            let matches = view.shows(repo: p.repo)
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
        .overlay(alignment: .bottom) { RowRule() }
    }
}
