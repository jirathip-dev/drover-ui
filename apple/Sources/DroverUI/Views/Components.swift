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
        case .live: return stale ? .neutral : .good
        case .connecting, .reconnecting: return .neutral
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

/// Compact floating toast banner, dismissed by its button or an upward swipe.
internal struct ToastBanner: View {
    /// Smallest side of the dismiss button's tap area.
    static let dismissTarget: CGFloat = 44

    @Environment(\.look) private var look
    @GestureState private var lift: CGFloat = 0
    let notice: ToastNotice
    let onDismiss: () -> Void

    /// Whether a finished drag was a deliberate upward swipe.
    static func dismisses(_ drag: CGSize) -> Bool {
        drag.height <= -20 && abs(drag.height) > abs(drag.width)
    }

    internal var body: some View {
        let tint = notice.tone.color(in: look.palette)
        HStack(spacing: 10) {
            Circle().fill(tint).frame(width: 7, height: 7)
            Text(notice.text)
                .ui(13, .medium, look)
                .foregroundStyle(look.palette.foreground)
                .lineLimit(2)
                .padding(.vertical, 10)
            Spacer(minLength: 4)
            Button(action: onDismiss) {
                Image(systemName: "xmark")
                    .font(.system(size: 13, weight: .bold))
                    .foregroundStyle(look.palette.mute)
                    .frame(width: Self.dismissTarget, height: Self.dismissTarget)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Dismiss notice")
        }
        .padding(.leading, 14)
        .surface(look, radius: 14)
        .overlay(
            RoundedRectangle(cornerRadius: look.radius(14))
                .strokeBorder(tint.opacity(0.45), lineWidth: 1)
        )
        .contentShape(Rectangle())
        .offset(y: lift)
        .gesture(
            DragGesture(minimumDistance: 10)
                .updating($lift) { drag, lift, _ in lift = min(drag.translation.height, 0) }
                .onEnded { if Self.dismisses($0.translation) { onDismiss() } }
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
                        statTile(title: "Needs you", value: values.dropFirst().first ?? 0, tone: .need)
                    }
                    Divider().gridCellUnsizedAxes(.horizontal)
                    GridRow {
                        statTile(title: "Queued", value: values.dropFirst(2).first ?? 0, tone: .accent)
                        statTile(title: "Merged · 24h", value: values.last ?? 0, tone: .good)
                    }
                }
                .lifted(look, radius: look.soft.cardRadius)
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

struct BoardSearch: View {
    @Environment(\.look) private var look
    @Bindable var model: BoardModel
    let prompt: String

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass").foregroundStyle(look.palette.mute)
            TextField(prompt, text: $model.searchText)
                .textFieldStyle(.plain).autocorrectionDisabled()
            if !model.searchText.isEmpty {
                Button("Clear", systemImage: "xmark.circle.fill") { model.searchText = "" }
                    .labelStyle(.iconOnly).foregroundStyle(look.palette.mute)
            }
        }
        .font(.subheadline).padding(.horizontal, 12)
        .frame(minHeight: 44)
        .sunk(look)
    }
}

struct RepoPicker: View {
    @Environment(\.look) private var look
    let model: BoardModel
    @State private var presented = false

    var body: some View {
        Button {
            presented = true
        } label: {
            HStack(spacing: 4) {
                Text(repoFilterLabel(filter: model.repoFilter)).lineLimit(1).truncationMode(.tail)
                Image(systemName: "chevron.down").font(.caption2)
            }.font(.subheadline.weight(.medium))
                .foregroundStyle(model.selectedRepo == nil ? look.palette.foreground : look.palette.link)
                .padding(.horizontal, 9)
                .frame(minHeight: 44)
                .lifted(look, radius: look.soft.controlRadius)
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Select repository · \(repoFilterLabel(filter: model.repoFilter))")
        .boardSheet(isPresented: $presented, model: model) { Repositories(model: model).environment(\.look, look) }
    }
}

/// Says how many paused repositories are hidden and switches to all of them. Stands in for the list when none is active.
struct HiddenRepos: View {
    @Environment(\.look) private var look
    let model: BoardModel

    var body: some View {
        if let notice = model.repoView.notice() {
            HStack(spacing: Metrics.inline) {
                Text(notice.text).foregroundStyle(look.palette.mute)
                Button(notice.action) { model.repoFilter = .all }
                    .buttonStyle(.plain).foregroundStyle(look.palette.link)
                    .frame(minHeight: 44).contentShape(Rectangle())
            }
            .font(.footnote)
            .frame(maxWidth: .infinity, alignment: notice.noneActive ? .center : .leading)
            .padding(.vertical, notice.noneActive ? 24 : 0)
        }
    }
}

private struct Repositories: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.look) private var look
    let model: BoardModel
    @State private var search = ""

    private func active(_ repo: FfiRepoStatus) -> Bool {
        model.snapshot.presentation?.activeRepos.contains(repo.name) ??
            (repo.queued > 0 || repo.openAsks > 0 || repo.inFlight > 0 || !repo.externalPrs.isEmpty)
    }

    var body: some View {
        let repos = model.repos.filter { search.isEmpty || $0.name.localizedCaseInsensitiveContains(search) }
        NavigationStack {
            List {
                choice(.active)
                choice(.all)
                section("Active", repos.filter { !$0.paused && active($0) })
                section("Idle", repos.filter { !$0.paused && !active($0) })
                section("Paused", repos.filter(\.paused))
                if repos.isEmpty { Text("No matching repositories").foregroundStyle(.secondary) }
            }
            .navigationTitle("Repositories")
            .searchable(text: $search, prompt: "Find a repository")
            .toolbar { Button("Done") { dismiss() } }
        }
    }

    private func choice(_ filter: FfiRepoFilter) -> some View {
        let picked = model.repoFilter == filter
        return Button { pick(filter) } label: {
            Label(repoFilterLabel(filter: filter), systemImage: picked ? "checkmark" : "square.stack")
        }.accessibilityAddTraits(picked ? .isSelected : [])
    }

    private func pick(_ filter: FfiRepoFilter) {
        if model.repoFilter != filter { model.haptics.play(.optionChosen) }
        model.repoFilter = filter
        dismiss()
    }

    @ViewBuilder private func section(_ title: String, _ repos: [FfiRepoStatus]) -> some View {
        if !repos.isEmpty {
            Section(title) {
                ForEach(repos) { repo in
                    HStack {
                        Button {
                            pick(.one(repo.name))
                        } label: {
                            VStack(alignment: .leading, spacing: 4) {
                                FieldLine {
                                    Text(repo.name).font(.body.weight(.medium)).foregroundStyle(look.palette.foreground)
                                    if let host = repoHost(provider: repo.provider) {
                                        PlaceBadge(host).font(.footnote).foregroundStyle(look.palette.mute)
                                    }
                                }
                                Text("\(repo.inFlight)/\(repo.effectiveCap) slots · \(model.queuedCount(for: repo.name)) queued · \(repo.integration)")
                                    .font(.caption).foregroundStyle(.secondary)
                                if repo.recoveryActive { Text("Recovery").foregroundStyle(look.palette.mute) }
                            }
                            .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                        }.buttonStyle(.plain)
                        if repo.name == model.selectedRepo { Image(systemName: "checkmark").foregroundStyle(look.palette.link) }
                        Menu {
                            Button(repo.paused ? "Resume \(repo.name)" : "Pause \(repo.name)") {
                                Task { await model.toggleRepoPause(repo) }
                            }
                            Button("Drive \(repo.name)") { Task { await model.drive(repo: repo.name) } }
                            Text("Max rounds · \(repo.maxRounds)")
                        } label: {
                            Image(systemName: "ellipsis.circle").frame(width: 44, height: 44)
                        }.accessibilityLabel("Actions for \(repo.name)")
                    }
                }
            }
        }
    }
}

internal struct DiffViewer: View {
    @Environment(\.look) private var look
    let diff: LoadedDiff
    let link: URL?

    internal var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                FieldLine {
                    Text(diff.patch.totals).foregroundStyle(look.palette.mute)
                    if let notice = diff.patch.notice {
                        Text(notice).foregroundStyle(look.palette.mute)
                        if let link { Link("Open full diff", destination: link).foregroundStyle(look.palette.link) }
                    }
                }
                .font(.system(.caption, design: .monospaced).weight(.semibold))
                .frame(maxWidth: .infinity, alignment: .leading)
                Button("Copy", systemImage: "doc.on.doc") { Clipboard.copy(diff.raw) }
                    .font(.caption)
                    .foregroundStyle(look.palette.link)
                    .buttonStyle(.plain)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 7)

            ActivitySource(block: diff.patch.block)
        }
        .padding(.vertical, 4)
        .background(look.palette.card, in: .rect(cornerRadius: 14))
        .textSelection(.enabled)
    }
}

/// A pull request diff parsed once by the shared core, off the main actor.
internal struct LoadedDiff: Sendable {
    let raw: String
    let patch: FfiPatch

    static func parse(_ raw: String) async -> LoadedDiff {
        await Task.detached { LoadedDiff(raw: raw, patch: patchView(raw: raw)) }.value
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
