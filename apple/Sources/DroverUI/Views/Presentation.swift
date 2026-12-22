import DroverFFI
import SwiftUI

enum Metrics {
    static let inline: CGFloat = 8
    static let row: CGFloat = 12
    static let sheet: CGFloat = 16
    static let staleSeconds: TimeInterval = 45
    static let cycleMilliseconds: Double = 900
}

extension FfiTone {
    func color(_ palette: Palette) -> Color {
        switch self {
        case .ok: palette.green
        case .warn: palette.amber
        case .bad: palette.red
        case .accent: palette.link
        case .purple: palette.purple
        case .cyan: palette.cyan
        case .muted: palette.mute
        }
    }
}

extension FfiIcon {
    var symbol: String {
        switch self {
        case .pull: "arrow.triangle.pull"
        case .branch: "arrow.triangle.branch"
        case .queue: "checklist"
        case .events: "text.alignleft"
        case .lanes: "waveform.path.ecg"
        case .ops: "slider.horizontal.3"
        case .alert: "exclamationmark.circle"
        case .check: "checkmark"
        case .claude: "sun.max"
        case .codex: "terminal"
        case .gemini: "sparkle"
        case .provider: "cpu"
        case .refresh: "arrow.clockwise"
        case .setup: "list.clipboard"
        case .settings: "gearshape"
        case .copy: "doc.on.doc"
        case .graph: "point.3.connected.trianglepath.dotted"
        case .repo: "book.closed"
        case .search: "magnifyingglass"
        }
    }
}

extension BoardModel {
    func forgeLink(_ kind: FfiForgeItem, repo: String, number: UInt64, url: String?) -> URL? {
        let status = snapshot.status?.repos.first { $0.name == repo }
        let raw = url.flatMap { $0.isEmpty ? nil : $0 } ?? status?.webUrl ?? ""
        let host = serverURL.flatMap { URL(string: $0)?.host } ?? ""
        let text = forgeUrl(kind: kind, repo: repo, number: number, url: raw, provider: status?.provider ?? "",
                            slug: status?.slug ?? "", base: "", pageHost: host)
        guard let link = URL(string: text), link.host != nil, ["https", "http"].contains(link.scheme) else { return nil }
        return link
    }

    func presentation(for lane: FfiLaneInfo) -> FfiLaneRow? {
        snapshot.presentation?.lanes.first { $0.name == lane.name }
    }

    func presentation(for item: FfiQueueEntry) -> FfiQueueRow? {
        snapshot.presentation?.entries.first { $0.repo == item.repo && $0.issue == item.issue }
    }

    func runningJob(_ activeLane: String?, paused: Bool) -> Bool {
        guard !paused, let activeLane else { return false }
        return snapshot.presentation?.lanes.first { $0.name == activeLane }?.moving == true
    }

    func fresh(at date: Date) -> Bool {
        boardState.connection == .live && !boardState.stale && boardState.lastError == nil
            && date.timeIntervalSince(lastSnapshotReceipt) <= Metrics.staleSeconds
    }
}

/// Wrap metadata as indivisible fields. A long branch or account can still wrap within its row.
struct FieldLine: Layout {
    var spacing: CGFloat = Metrics.inline
    var lineSpacing: CGFloat = 5

    private func lines(_ subviews: Subviews, width: CGFloat) -> ([CGRect], CGSize) {
        var rects: [CGRect] = []
        var x: CGFloat = 0, y: CGFloat = 0, height: CGFloat = 0, furthest: CGFloat = 0
        for view in subviews {
            let size = view.sizeThatFits(ProposedViewSize(width: width, height: nil))
            if x > 0 && x + size.width > width {
                x = 0
                y += height + lineSpacing
                height = 0
            }
            rects.append(CGRect(origin: CGPoint(x: x, y: y), size: size))
            x += size.width
            furthest = max(furthest, x)
            x += spacing
            height = max(height, size.height)
        }
        return (rects, CGSize(width: furthest, height: y + height))
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        lines(subviews, width: proposal.width ?? .greatestFiniteMagnitude).1
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let boxes = lines(subviews, width: bounds.width).0
        for (view, box) in zip(subviews, boxes) {
            view.place(at: CGPoint(x: bounds.minX + box.minX, y: bounds.minY + box.minY),
                       anchor: .topLeading, proposal: ProposedViewSize(box.size))
        }
    }
}

/// Only a recent snapshot can animate. VoiceOver reads the accompanying status instead of the ornament.
struct WorkSignal: View {
    @Environment(\.accessibilityReduceMotion) private var reduce
    @Environment(\.scenePhase) private var phase
    @Environment(\.look) private var look
    let model: BoardModel
    let moving: Bool
    var showIdleDot = true

    var body: some View {
        Group {
            if moving {
                TimelineView(.periodic(from: .now, by: 3)) { tick in
                    if model.fresh(at: tick.date) {
                        bars(!reduce && phase == .active && !look.still)
                    } else { idle }
                }
            } else { idle }
        }.accessibilityHidden(true)
    }

    @ViewBuilder private var idle: some View {
        if showIdleDot { Circle().frame(width: 7, height: 7) }
    }

    private func bars(_ animate: Bool) -> some View {
        TimelineView(.animation(minimumInterval: 1 / 20, paused: !animate)) { clock in
            let t = clock.date.timeIntervalSinceReferenceDate * 1000 / Metrics.cycleMilliseconds
            HStack(spacing: 2) {
                ForEach(0..<3, id: \.self) { i in
                    let wave = sin((t - Double(i) / 3) * 2 * Double.pi)
                    Capsule().frame(width: 2.5, height: animate ? 9 + 4 * wave : (i == 1 ? 13 : 7))
                }
            }.frame(width: 14, height: 14)
        }
    }
}

struct RowTitle: View {
    @Environment(\.look) private var look
    let title: String
    let state: String
    let tone: Color
    var age: String = ""
    var expanded = false

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .firstTextBaseline, spacing: Metrics.inline) {
                label.layoutPriority(1)
                Spacer(minLength: 2)
                status.fixedSize()
            }
            VStack(alignment: .leading, spacing: 3) { label; status }
        }.frame(maxWidth: .infinity, alignment: .leading)
    }

    private var label: some View {
        Text(verbatim: title).font(.body.weight(.medium)).foregroundStyle(look.palette.foreground)
            .lineLimit(expanded ? nil : 2).fixedSize(horizontal: false, vertical: true)
    }
    private var status: some View {
        HStack(spacing: 6) {
            Text(state).foregroundStyle(tone)
            if !age.isEmpty { Text(age).monospacedDigit().foregroundStyle(look.palette.mute) }
        }.font(.caption.weight(.medium))
    }
}
