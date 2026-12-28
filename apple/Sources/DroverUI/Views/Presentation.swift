import DroverFFI
import SwiftUI

enum Metrics {
    static let inline: CGFloat = 8
    static let row: CGFloat = 12
    static let sheet: CGFloat = 16
    static let staleSeconds: TimeInterval = 45
    static let cycleMilliseconds: Double = 900
}

extension Tone {
    /// The same tone for the shared Rust view rules.
    var shared: FfiTone {
        switch self {
        case .neutral: .muted
        case .good: .ok
        case .need: .need
        case .bad: .bad
        case .accent: .accent
        case .blue: .blue
        case .pink: .pink
        case .purple: .purple
        case .cyan: .cyan
        }
    }
}

extension FfiTone {
    func color(_ palette: Palette) -> Color {
        switch self {
        case .ok: palette.green
        case .need: palette.need
        case .bad: palette.red
        case .accent: palette.link
        case .blue: palette.blue
        case .pink: palette.pink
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
        case .fleet: "square.grid.2x2"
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
        case .fix: "wrench"
        case .review: "eye"
        case .merge: "arrow.triangle.merge"
        case .inbox: "tray"
        case .code: "chevron.left.forwardslash.chevron.right"
        case .jobs: "clock"
        case .repo: "book.closed"
        case .search: "magnifyingglass"
        case .host: "desktopcomputer"
        case .cloud: "cloud"
        case .anvil: "hammer"
        case .github: "cat"
        case .gitlab: "pawprint"
        case .pass: "checkmark.seal"
        case .fail: "xmark.seal"
        case .tick: "checkmark.circle"
        case .cross: "xmark.circle"
        case .talk: "text.bubble"
        case .pause: "pause.circle"
        case .dot: "smallcircle.filled.circle"
        case .fleet: "square.grid.2x2"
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

    func queueEntry(for test: FfiTestRow) -> FfiQueueEntry? {
        snapshot.queue.first { $0.repo == test.repo && $0.issue == test.issue && $0.stage == .checking }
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
    var style: FfiPhase?
    var showIcon = false
    var size: CGFloat = 15

    var body: some View {
        Group {
            if moving && style?.cycleMs != 0 {
                TimelineView(.periodic(from: .now, by: 3)) { tick in
                    if model.fresh(at: tick.date) {
                        active(animate: !reduce && phase == .active && !look.still)
                    } else { idle }
                }
            } else { idle }
        }
        .frame(minWidth: size + 1, minHeight: size + 3)
        .accessibilityHidden(true)
    }

    @ViewBuilder private var idle: some View {
        if showIcon { icon } else { Circle().frame(width: 7, height: 7) }
    }

    private var icon: some View {
        Image(systemName: style?.icon.symbol ?? FfiIcon.queue.symbol)
            .font(.system(size: size, weight: .medium))
    }

    private func active(animate: Bool) -> some View {
        TimelineView(.animation(minimumInterval: 1 / 20, paused: !animate)) { clock in
            let cycle = style.map { Double($0.cycleMs) } ?? Metrics.cycleMilliseconds
            let t = (clock.date.timeIntervalSinceReferenceDate * 1000 / max(1, cycle)).truncatingRemainder(dividingBy: 1)
            if showIcon {
                movingIcon(t, animate: animate)
            } else {
                HStack(spacing: 2) {
                    ForEach(0..<3, id: \.self) { i in
                        Capsule().frame(width: 2.5, height: animate ? height(i, t) : (i == 1 ? 13 : 7))
                    }
                }
            }
        }
    }

    @ViewBuilder private func movingIcon(_ t: Double, animate: Bool) -> some View {
        let wave = cos(t * 2 * Double.pi)
        if !animate { icon }
        else if style?.rhythm == .steps {
            let rise = min(1, min(t, 1 - t) * 4)
            icon.offset(y: -rise).opacity(0.55 + rise * 0.45)
        } else if style?.rhythm == .breathe {
            icon.opacity(0.775 - 0.225 * wave)
        } else {
            icon.rotationEffect(.degrees(-9 * wave)).opacity(0.84 - wave * 0.16)
        }
    }

    private func height(_ i: Int, _ t: Double) -> CGFloat {
        let offset: Double = switch style?.rhythm ?? .wave {
        case .wave: Double(i) / 3
        case .steps: Double(i) / 7.5
        case .breathe: i == 1 ? 0.5 : 0
        }
        let wave = -cos((t - offset) * 2 * Double.pi)
        return 8 + 4 * (style?.rhythm == .steps ? min(1, max(-1, wave * 2)) : wave)
    }
}

/// The right edge of a row: its state as one icon with the age below it. The icon carries its own label.
struct StateEnd: View {
    @Environment(\.look) private var look
    @ScaledMetric(relativeTo: .body) private var size: CGFloat = 17
    let model: BoardModel
    let signal: FfiSignal
    var phase: FfiPhase?
    let age: String

    var body: some View {
        VStack(alignment: .trailing, spacing: 3) {
            WorkSignal(model: model, moving: phase != nil,
                       style: phase ?? FfiPhase(icon: signal.icon, tone: signal.tone, rhythm: .wave, cycleMs: 0),
                       showIcon: true, size: size)
                .foregroundStyle(signal.tone.color(look.palette))
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text(verbatim: signal.label))
                .accessibilityAddTraits(.isImage)
                .help(Text(verbatim: signal.label))
            if !age.isEmpty {
                Text(verbatim: age).font(.caption.weight(.medium)).monospacedDigit().foregroundStyle(look.palette.mute)
            }
        }
        .fixedSize()
    }
}

/// The word a row keeps when its icon is not enough. VoiceOver already hears it from the icon.
struct StateWord: View {
    @Environment(\.look) private var look
    let signal: FfiSignal

    var body: some View {
        if let word = signal.word {
            Text(verbatim: word).fontWeight(.medium).foregroundStyle(signal.tone.color(look.palette))
                .fixedSize().accessibilityHidden(true)
        }
    }
}

/// A machine or repository host. VoiceOver hears the full phrase instead of the icon and name.
struct PlaceBadge: View {
    let icon: FfiIcon?
    let label: String
    let spoken: String
    var caption = ""

    init(icon: FfiIcon?, label: String, spoken: String) {
        (self.icon, self.label, self.spoken) = (icon, label, spoken)
    }

    init(_ badge: FfiBadge, captioned: Bool = false) {
        self.init(icon: badge.icon, label: badge.label, spoken: badge.spoken)
        if captioned { caption = badge.caption }
    }

    var body: some View {
        HStack(spacing: 3) {
            if !caption.isEmpty { Text(verbatim: caption) }
            if let icon { Image(systemName: icon.symbol) }
            Text(verbatim: label)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: spoken))
    }
}

struct RowRule: View {
    @Environment(\.look) private var look
    @Environment(\.displayScale) private var scale

    var body: some View {
        look.palette.line.frame(height: 1 / scale).allowsHitTesting(false).accessibilityHidden(true)
    }
}

struct RowTitle: View {
    @Environment(\.look) private var look
    let title: String
    var state = ""
    var tone = Color.primary
    var age: String = ""
    var expanded = false
    var reference = ""

    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        Group {
            if typeSize.isAccessibilitySize {
                VStack(alignment: .leading, spacing: 3) { label; status }
            } else {
                HStack(alignment: .firstTextBaseline, spacing: Metrics.inline) {
                    label.frame(maxWidth: .infinity, alignment: .leading)
                    status.fixedSize()
                }
            }
        }.frame(maxWidth: .infinity, alignment: .leading)
    }

    private var label: some View {
        Group {
            if reference.isEmpty {
                Text(verbatim: title).fontWeight(.medium)
            } else {
                Text("\(Text(verbatim: reference).bold())  \(Text(verbatim: title))")
            }
        }
        .font(.body)
        .foregroundStyle(look.palette.foreground)
        .lineLimit(expanded || typeSize.isAccessibilitySize ? nil : 1)
        .fixedSize(horizontal: false, vertical: true)
    }
    private var status: some View {
        HStack(spacing: 6) {
            if !state.isEmpty { Text(state).foregroundStyle(tone) }
            if !age.isEmpty { Text(age).monospacedDigit().foregroundStyle(look.palette.mute) }
        }.font(.caption.weight(.medium))
    }
}
