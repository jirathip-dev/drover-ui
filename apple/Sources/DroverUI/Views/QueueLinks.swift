import DroverFFI
import SwiftUI

/// One line of the queue. Its ID follows the issue, not the position, so an open dialog stays with its own row.
enum QueueLine: Identifiable {
    case section(String, UInt64)
    case epic(String, UInt64, folded: Bool, id: String)
    case bundle(FfiBundle, UInt64)
    case issue(FfiQueueEntry, bundled: Bool)
    var key: String {
        if case let .issue(entry, _) = self { entry.id } else { "" }
    }
    var id: String {
        switch self {
        case .section(let name, _): "section-" + name
        case .epic(_, _, _, let id): "epic-" + id
        case .bundle(let bundle, _): "bundle-" + bundle.key
        case .issue(let entry, _): entry.id
        }
    }
}

/// A section title, or the card with every line of that section.
struct QueueCard: Identifiable {
    struct Row: Identifiable {
        let line: QueueLine
        let rail: FfiRailRow
        var id: String { line.id }
    }
    let id: String
    let titled: Bool
    var rows: [Row]

    static func group(_ lines: [QueueLine], _ rails: [FfiRailRow]) -> [QueueCard] {
        zip(lines, rails).reduce(into: []) { cards, item in
            let row = Row(line: item.0, rail: item.1)
            if case .section = row.line {
                cards.append(QueueCard(id: row.id, titled: true, rows: [row]))
            } else if let last = cards.indices.last, !cards[last].titled {
                cards[last].rows.append(row)
            } else {
                cards.append(QueueCard(id: "card-" + (cards.last?.id ?? ""), titled: false, rows: [row]))
            }
        }
    }
}

struct QueueRows: View {
    @Environment(\.look) private var look
    @Environment(\.horizontalSizeClass) private var sizeClass
    let entries: [FfiQueueEntry]
    let model: BoardModel
    let groupEpics: Bool
    let graph: Bool
    @State private var focus: String?
    @State private var folded: Set<String> = []

    private var lines: [QueueLine] {
        let labels = groupEpics ? model.epicNames : [:]
        let rows = Dictionary((model.snapshot.presentation?.entries ?? []).map { ("\($0.repo)#\($0.issue)", $0) }) { first, _ in first }
        let active = entries.filter { rows[$0.id]?.inProgress == true }
        let queued = entries.filter { rows[$0.id]?.inProgress != true }.sorted { $0.position < $1.position }
        let shown = active + queued
        let slots = shown.map {
            FfiQueueSlot(inProgress: rows[$0.id]?.inProgress == true, epic: labels[$0.id], bundle: rows[$0.id]?.bundle)
        }
        var section = ""
        return queueLines(slots: slots, folded: Array(folded)).compactMap { line in
            switch line {
            case .section(let title, let count):
                section = title
                return .section(title, count)
            case .epic(let slug, let visible, let folded):
                return .epic(slug, visible, folded: folded, id: section + "-" + slug)
            case .bundle(let key, let count, _):
                return model.snapshot.presentation?.bundles.first { $0.key == key }.map { .bundle($0, count) }
            case .row(let index, _, let bundled):
                return .issue(shown[Int(index)], bundled: bundled)
            }
        }
    }

    var body: some View {
        let rows = lines
        let keys = rows.map(\.key)
        let rails = queueRails(keys: keys, edges: graph ? model.snapshot.presentation?.graph ?? [] : [],
                               focus: focus, compact: sizeClass == .compact)
        VStack(alignment: .leading, spacing: 0) {
            ForEach(QueueCard.group(rows, rails)) { card in
                if card.titled {
                    ForEach(card.rows) { row($0, last: true) }.padding(.horizontal, 14)
                } else {
                    VStack(alignment: .leading, spacing: 0) {
                        ForEach(card.rows) { row($0, last: $0.id == card.rows.last?.id) }
                    }.softCard(look)
                }
            }
        }
        .onChange(of: keys) { focus = nil }
        .onChange(of: graph) { focus = nil }
    }

    private func row(_ row: QueueCard.Row, last: Bool) -> some View {
        let (line, rail) = (row.line, row.rail)
        return content(line, last: last)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.trailing, CGFloat(rail.width))
            .background(rail.focused ? look.palette.link.opacity(0.09) : Color.clear)
            .overlay(alignment: .trailing) {
                if rail.width > 0 {
                    DependencyRail(rail: rail, key: line.key) { focus = rail.focused ? nil : line.key }
                }
            }
    }

    @ViewBuilder private func content(_ line: QueueLine, last: Bool) -> some View {
        switch line {
        case .section(let name, let count):
            Text("\(name) · \(count)").font(.subheadline.weight(.medium))
                .foregroundStyle(look.palette.mute).padding(.top, 14).padding(.bottom, Metrics.inline).accessibilityAddTraits(.isHeader)
        case .epic(let slug, let count, let closed, _):
            Button {
                if !folded.insert(slug).inserted { folded.remove(slug) }
            } label: {
                Label("\(slug) · \(model.epicProgressLabel(slug, visible: Int(count)))", systemImage: closed ? "chevron.right" : "chevron.down")
                    .font(.subheadline.weight(.medium)).foregroundStyle(look.palette.mute).frame(minHeight: 44)
            }
        case .bundle(let bundle, let shown):
            BundleHeading(model: model, bundle: bundle, shown: shown).padding(.top, Metrics.inline)
        case .issue(let entry, let bundled):
            QueueRowCard(entry: entry, model: model, last: last)
                .padding(.leading, bundled ? Metrics.row : 0)
                .overlay(alignment: .leading) {
                    if bundled { look.palette.line.frame(width: 2).accessibilityHidden(true) }
                }
        }
    }
}

/// The shared status of pull requests that are checked together. VoiceOver hears it in full words.
struct BundleHeading: View {
    @Environment(\.look) private var look
    let model: BoardModel
    let bundle: FfiBundle
    let shown: UInt64

    var body: some View {
        let heading = bundleHeading(bundle: bundle, shown: shown, now: model.referenceNow)
        HStack(alignment: .firstTextBaseline, spacing: Metrics.inline) {
            WorkSignal(model: model, moving: bundle.running, style: heading.phase, showIcon: true)
                .foregroundStyle(heading.phase.tone.color(look.palette))
            Text(verbatim: heading.label).font(.subheadline.weight(.medium))
                .foregroundStyle(look.palette.mute).fixedSize(horizontal: false, vertical: true)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: heading.spoken))
        .accessibilityAddTraits(.isHeader)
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
                context.fill(dot, with: .color(rail.focused ? palette.link : rail.blocked ? palette.raised : palette.mute))
                if rail.blocked { context.stroke(dot, with: .color(palette.mute), lineWidth: 1.6) }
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
                VStack(spacing: 0) {
                    ForEach(rows, id: \.self) { row in
                        PullAction(model: model, pr: row, last: row == rows.last)
                    }
                }.softCard(look).padding(.top, Metrics.inline)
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
    let last: Bool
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
                if pr.draft { Text("Draft") }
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
        .overlay(alignment: .bottom) { if !last { RowRule() } }
        .contentShape(Rectangle())
        .modifier(RowSwipe(actions: model.actions(for: pr), model: model))
    }
}
