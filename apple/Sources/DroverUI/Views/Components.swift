// Shared SwiftUI building blocks: connection dot, stats strip with 7d sparkline, quota strip, repo pills, and diff viewer.
import DroverFFI
import SwiftUI

#if canImport(UIKit)
    import UIKit
#elseif canImport(AppKit)
    import AppKit
#endif

/// Cross-platform clipboard helper for copying SHAs, URLs, and lane logs.
internal enum Clipboard {
    internal static func copy(_ text: String) {
        #if canImport(UIKit)
            UIPasteboard.general.string = text
        #elseif canImport(AppKit)
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(text, forType: .string)
        #endif
    }
}

/// Decodes raw PNG/JPEG bytes into a SwiftUI `Image` across iOS, iPadOS, and macOS.
internal func platformImage(from data: Data) -> Image? {
    #if canImport(UIKit)
        UIImage(data: data).map(Image.init(uiImage:))
    #elseif canImport(AppKit)
        NSImage(data: data).map(Image.init(nsImage:))
    #else
        nil
    #endif
}

/// Live SSE connection indicator matching the Web header status dot.
internal struct ConnectionBadge: View {
    @Environment(\.look) private var look
    let state: FfiConnectionState
    let stale: Bool
    let isDemo: Bool

    private var tone: Tone {
        if isDemo { return .accent }
        switch state {
        case .live: return stale ? .warn : .good
        case .connecting, .reconnecting: return .warn
        case .offline, .disconnected: return .bad
        }
    }

    private var label: String {
        if isDemo { return "demo" }
        switch state {
        case .live: return stale ? "stale" : "live"
        case .connecting: return "connecting"
        case .reconnecting: return "reconnecting"
        case .offline: return "offline"
        case .disconnected: return "disconnected"
        }
    }

    internal var body: some View {
        let color = tone.color(in: look.palette)
        HStack(spacing: 6) {
            Circle().fill(color).frame(width: 8, height: 8)
            Text(label.capitalized)
                .font(.caption.weight(.semibold))
                .foregroundStyle(color)
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 4)
         .accessibilityLabel("Connection \(label)")
    }
}

/// Compact floating toast banner.
internal struct ToastBanner: View {
    @Environment(\.look) private var look
    let notice: ToastNotice
    let onDismiss: () -> Void

    internal var body: some View {
        let tint = notice.tone.color(in: look.palette)
        HStack(spacing: 10) {
            Circle().fill(tint).frame(width: 7, height: 7)
            Text(notice.text)
                .ui(13, .medium, look)
                .foregroundStyle(look.palette.foreground)
                .lineLimit(2)
            Spacer(minLength: 4)
            Button(action: onDismiss) {
                Image(systemName: "xmark")
                    .font(.system(size: 11, weight: .bold))
                    .foregroundStyle(look.palette.mute)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Dismiss notice")
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .surface(look, radius: 14)
        .overlay(
            RoundedRectangle(cornerRadius: look.radius(14))
                .strokeBorder(tint.opacity(0.45), lineWidth: 1)
        )
    }
}

/// Top dashboard metric cards + 7-day merged sparkline matching the Web Queue header.
internal struct StatsStripView: View {
    @Environment(\.look) private var look
    let stats: FfiDashboardStats

    let model: BoardModel
    @State private var expanded = false

    internal var body: some View {
        let values = model.snapshot.presentation?.summary ?? [UInt64(model.liveLaneCount), UInt64(model.allOpenAsksCount), stats.queued, stats.doneToday]
        VStack(spacing: Metrics.inline) {
            Button { expanded.toggle() } label: {
                Grid(alignment: .leading, horizontalSpacing: 0, verticalSpacing: 0) {
                    GridRow {
                        statTile(title: "Live lanes", value: values.first ?? 0, tone: .good)
                        statTile(title: "Needs you", value: values.dropFirst().first ?? 0, tone: .warn)
                    }
                    Divider().gridCellUnsizedAxes(.horizontal)
                    GridRow {
                        statTile(title: "Queued", value: values.dropFirst(2).first ?? 0, tone: .accent)
                        statTile(title: "Merged · 24h", value: values.last ?? 0, tone: .good)
                    }
                }
                .background(look.palette.card, in: .rect(cornerRadius: 14))
            }.buttonStyle(.plain).accessibilityHint(expanded ? "Collapse statistics" : "Show statistics")
            if expanded {
                FieldLine(spacing: 18, lineSpacing: 8) {
                    sparkTile
                    if let ui = model.snapshot.presentation { Text("\(ui.blocked) blocked") }
                    Text("\(stats.inFlight) in flight")
                    Text("\(stats.inFlightCap) slots")
                    Text("\(stats.busy) busy")
                    Text("\(stats.approval) approvals")
                    Text("\(stats.owner) owner")
                    Text("\(stats.rateLimited) rate limited")
                    Text("\(stats.roundsPerIssue, specifier: "%.1f") rounds per issue")
                    Text("\(stats.inProgress) in progress")
                    Text("\(model.snapshot.issues.count) open issues")
                }.font(.footnote).monospacedDigit().foregroundStyle(look.palette.mute)
            }
        }.padding(.horizontal, Metrics.sheet)
    }

    private func statTile(title: String, value: UInt64, tone: Tone) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(title)
                .font(.caption.weight(.medium))
                .foregroundStyle(look.palette.mute)
            Text(value, format: .number)
                .font(.title3.weight(.semibold)).monospacedDigit()
                .foregroundStyle((value == 0 ? Tone.neutral : tone).color(in: look.palette))
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 12)
        .padding(.vertical, 9)

    }

    private var sparkTile: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 6) {
                Text("Merged · 7d")
                    .font(.caption.weight(.medium))
                    .foregroundStyle(look.palette.mute)
                Text("\(stats.merged7d)")
                    .font(.footnote.weight(.medium)).monospacedDigit()
                    .foregroundStyle(look.palette.lead)
            }
            SparklineView(values: stats.mergedDaily, color: look.palette.lead)
                .frame(width: 92, height: 18)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)

    }
}

/// Minimal area + line sparkline for `stats.mergedDaily`.
internal struct SparklineView: View {
    let values: [UInt64]
    let color: Color

    internal var body: some View {
        GeometryReader { geo in
            let maxVal = max(values.max() ?? 1, 1)
            let count = max(values.count, 2)
            let stepX = geo.size.width / CGFloat(count - 1)
            let points: [CGPoint] = values.enumerated().map { idx, val in
                let x = CGFloat(idx) * stepX
                let ratio = CGFloat(val) / CGFloat(maxVal)
                let y = geo.size.height - (ratio * (geo.size.height - 2)) - 1
                return CGPoint(x: x, y: y)
            }
            if points.count >= 2 {
                Path { path in
                    path.move(to: CGPoint(x: points[0].x, y: geo.size.height))
                    for pt in points { path.addLine(to: pt) }
                    path.addLine(to: CGPoint(x: points[points.count - 1].x, y: geo.size.height))
                    path.closeSubpath()
                }
                .fill(color.opacity(0.18))

                Path { path in
                    path.move(to: points[0])
                    for pt in points.dropFirst() { path.addLine(to: pt) }
                }
                .stroke(color, style: StrokeStyle(lineWidth: 1.6, lineCap: .round, lineJoin: .round))
            }
        }
    }
}

/// One-line heavy build slots & per-provider `% left` strip (tapping opens Limits & Barn sheet).
internal struct HostQuotaStrip: View {
    @Environment(\.look) private var look
    let status: FfiStatusSnapshot
    let onTap: () -> Void

    internal var body: some View {
        Button(action: onTap) {
            HStack(spacing: 10) {
                HStack(spacing: 5) {
                    Image(systemName: "cpu")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(look.palette.mute)
                    Text("heavy \(status.heavy.active)/\(status.heavy.max)")
                        .mono(11, .semibold)
                        .foregroundStyle(status.heavy.active >= status.heavy.max && status.heavy.max > 0 ? look.palette.amber : look.palette.foreground)
                }

                ForEach(status.accounts) { group in
                    let lead = group.accounts.first(where: { $0.name == group.active }) ?? group.accounts.first
                    let left = lead?.leftPct
                    let tone = Formatting.quotaTone(leftPct: left)
                    HStack(spacing: 4) {
                        Circle().fill(tone.color(in: look.palette)).frame(width: 6, height: 6)
                        Text("\(group.provider) \(left.map { "\($0)%" } ?? "—")")
                            .mono(11, .semibold)
                            .foregroundStyle(tone.color(in: look.palette))
                    }
                }

                Spacer(minLength: 4)
                Image(systemName: "chevron.right")
                    .font(.system(size: 10, weight: .bold))
                    .foregroundStyle(look.palette.mute)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .surface(look, radius: 12, interactive: true)
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Open limits and usage")
    }
}

/// Active repo filter pills showing queued count (not total open issues, matching Web `#36`) and pause state.
internal struct RepoPillBar: View {
    @Environment(\.look) private var look
    let model: BoardModel

    internal var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                pill(
                    title: "All",
                    count: model.selectedTab == .queue ? model.snapshot.queue.count : nil,
                    paused: false,
                    asks: 0,
                    selected: model.selectedRepo == nil
                ) {
                    model.selectedRepo = nil
                }

                Menu("All Repos", systemImage: "chevron.down") {
                    ForEach(model.repos.filter { !$0.paused }) { repo in
                        Button(repo.name) { model.selectedRepo = repo.name }
                    }
                    Section("Paused") {
                        ForEach(model.repos.filter(\.paused)) { repo in
                            Button(repo.name) { model.selectedRepo = repo.name }
                        }
                    }
                }
                .font(.subheadline).foregroundStyle(look.palette.mute)
                ForEach(model.repos.filter(isVisible)) { repo in
                    pill(
                        title: repo.name,
                        count: model.selectedTab == .queue ? model.queuedCount(for: repo.name) : nil,
                        paused: repo.paused,
                        asks: Int(repo.openAsks),
                        selected: model.selectedRepo == repo.name
                    ) {
                        model.selectedRepo = model.selectedRepo == repo.name ? nil : repo.name
                    }
                    .contextMenu {
                        Button(repo.paused ? "Resume \(repo.name)" : "Pause \(repo.name)") {
                            Task { await model.toggleRepoPause(repo) }
                        }
                        Button("Drive \(repo.name)") {
                            Task { await model.drive(repo: repo.name) }
                        }
                    }
                }
            }
            .padding(.horizontal, 16)
        }
    }

    private func isVisible(_ repo: FfiRepoStatus) -> Bool {
        if model.selectedRepo == repo.name { return true }
        if let ui = model.snapshot.presentation { return ui.activeRepos.contains(repo.name) }
        return !repo.paused && (repo.queued > 0 || repo.openAsks > 0 || !repo.externalPrs.isEmpty
            || model.snapshot.queue.contains { $0.repo == repo.name && $0.prNumber != nil }
            || model.snapshot.lanes.contains { $0.repo == repo.name && $0.isLive })
    }

    private func pill(
        title: String, count: Int?, paused: Bool, asks: Int, selected: Bool, action: @escaping () -> Void
    ) -> some View {
        let shape = RoundedRectangle(cornerRadius: look.radius(14))
        return Button(action: action) {
            HStack(spacing: 6) {
                if paused {
                    Image(systemName: "pause.circle.fill")
                        .font(.system(size: 11))
                        .foregroundStyle(look.palette.amber)
                }
                Text(title)
                    .font(.system(size: 12, weight: selected ? .bold : .medium, design: look.design))
                    .foregroundStyle(selected ? look.palette.background : look.palette.foreground)
                if let count, count > 0 { Text("\(count)")
                    .mono(11, .semibold)
                    .foregroundStyle(selected ? look.palette.background.opacity(0.85) : look.palette.mute)
                }
                if (model.snapshot.presentation?.pulls ?? []).contains(where: { $0.repo == title }) {
                    Image(systemName: FfiIcon.pull.symbol).font(.caption)
                        .foregroundStyle(selected ? look.palette.background : look.palette.link)
                        .accessibilityLabel("Untracked or draft pull requests")
                }
                if asks > 0 {
                    Label("\(asks)", systemImage: "exclamationmark.bubble")
                        .mono(10, .bold)
                        .foregroundStyle(selected ? look.palette.background : look.palette.amber)
                }
            }
            .padding(.horizontal, 11)
            .padding(.vertical, 6)
            .background(selected ? look.palette.lead : look.cardFill, in: shape)
            .overlay(shape.strokeBorder(selected ? Color.clear : look.cardEdge, lineWidth: 1))
        }
        .buttonStyle(.plain)
    }
}

/// Color-coded unified diff viewer shared by Issue Detail and Structured Event sheets.
internal struct DiffViewer: View {
    @Environment(\.look) private var look
    let diffText: String

    private var parsed: ParsedDiff { ParsedDiff.parse(diffText) }

    internal var body: some View {
        let diff = parsed
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                Text("\(diff.filesChanged) file(s)")
                    .mono(11, .semibold)
                    .foregroundStyle(look.palette.mute)
                Text("+\(diff.additions)")
                    .mono(11, .bold)
                    .foregroundStyle(look.palette.green)
                Text("-\(diff.deletions)")
                    .mono(11, .bold)
                    .foregroundStyle(look.palette.red)
                Spacer()
                Button("Copy") { Clipboard.copy(diffText) }
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(look.palette.link)
                    .buttonStyle(.plain)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .overlay(alignment: .bottom) { Divider().overlay(look.palette.line) }

            ActivityText(blocks: activityBlocks(raw: diffText, lane: false, diff: true))
        }
    }
}

internal struct EmptyStateCard: View {
    @Environment(\.look) private var look
    let icon: String
    let title: String
    let subtitle: String

    internal var body: some View {
        VStack(spacing: 10) {
            Image(systemName: icon)
                .font(.system(size: 28, weight: .light))
                .foregroundStyle(look.palette.mute)
            Text(title)
                .ui(16, .semibold, look)
                .foregroundStyle(look.palette.foreground)
            Text(subtitle)
                .ui(13, .regular, look)
                .foregroundStyle(look.palette.mute)
                .multilineTextAlignment(.center)
        }
        .frame(maxWidth: .infinity)
        .padding(28)
        .panelCard(look, radius: 16)
    }
}
