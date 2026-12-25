// Widget and Live Activity faces over the rows Rust prepared: counters only, readable on a locked screen.
import DroverFFI
import SwiftUI

extension View {
    /// The board's Light or Dark colours, following the system the way widgets must.
    public func fleetLook() -> some View { modifier(FleetLook()) }
}

private struct FleetLook: ViewModifier {
    @Environment(\.colorScheme) private var scheme

    func body(content: Content) -> some View {
        content.environment(\.look, Look(scheme: scheme == .dark ? .cleanDark : .cleanLight))
    }
}

/// When the numbers were read, in red once they are too old to trust.
private struct FleetAge: View {
    @Environment(\.look) private var look
    let glance: FfiFleetGlance

    var body: some View {
        let date = Date(timeIntervalSince1970: TimeInterval(glance.updatedAt))
        Text("\(date, style: .relative) ago")
            .font(.caption2)
            .foregroundStyle(glance.stale ? look.palette.red : look.palette.mute)
            .lineLimit(1)
            .accessibilityLabel("Updated \(date.formatted(.relative(presentation: .named)))")
    }
}

private struct FleetRowLine: View {
    @Environment(\.look) private var look
    let row: FfiFleetRow

    var body: some View {
        HStack(spacing: Metrics.inline) {
            Text(row.label)
                .foregroundStyle(look.palette.mute)
            Spacer(minLength: 0)
            Text(row.value)
                .fontWeight(.semibold)
                .monospacedDigit()
                .foregroundStyle(fleetRowTone(row: row)?.color(look.palette) ?? look.palette.foreground)
        }
        .font(.caption)
        .lineLimit(1)
        .minimumScaleFactor(0.8)
        .accessibilityElement(children: .combine)
    }
}

/// Shown until the app has connected and shared a board.
private struct FleetEmpty: View {
    @Environment(\.look) private var look

    var body: some View {
        Text("Open Drover to connect")
            .font(.caption)
            .foregroundStyle(look.palette.mute)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// Home Screen widget; the medium size links every row.
public struct FleetHome: View {
    @Environment(\.look) private var look
    let glance: FfiFleetGlance?
    let wide: Bool

    public init(glance: FfiFleetGlance?, wide: Bool) {
        self.glance = glance
        self.wide = wide
    }

    public var body: some View {
        if let glance {
            if wide {
                HStack(spacing: Metrics.sheet) {
                    VStack(alignment: .leading) {
                        headline(glance)
                        Spacer(minLength: 0)
                        FleetAge(glance: glance)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    VStack(spacing: Metrics.inline) {
                        ForEach(glance.rows, id: \.label) { row in
                            if let url = URL(string: row.url) {
                                Link(destination: url) { FleetRowLine(row: row) }
                            }
                        }
                    }
                    .frame(maxWidth: .infinity)
                }
            } else {
                VStack(alignment: .leading, spacing: 4) {
                    headline(glance)
                    Spacer(minLength: 0)
                    ForEach(glance.rows.dropFirst(), id: \.label) { FleetRowLine(row: $0) }
                    FleetAge(glance: glance)
                }
            }
        } else {
            FleetEmpty()
        }
    }

    private func headline(_ glance: FfiFleetGlance) -> some View {
        Text(glance.headline)
            .font(.headline)
            .foregroundStyle(fleetTone(counters: glance.counters)?.color(look.palette) ?? look.palette.foreground)
            .lineLimit(2)
            .minimumScaleFactor(0.8)
    }
}

/// Lock Screen accessory shapes.
public enum FleetAccessoryShape: Sendable {
    case inline, circular, rectangular
}

/// Lock Screen accessory; stale numbers are marked, not hidden.
public struct FleetAccessory: View {
    let glance: FfiFleetGlance?
    let shape: FleetAccessoryShape

    public init(glance: FfiFleetGlance?, shape: FleetAccessoryShape) {
        self.glance = glance
        self.shape = shape
    }

    public var body: some View {
        switch shape {
        case .inline:
            Text(text)
        case .circular:
            VStack(spacing: 0) {
                Image(systemName: glance?.stale == false ? "exclamationmark.bubble" : "clock.badge.questionmark")
                    .font(.caption)
                Text(glance.map { "\($0.counters.openAsks)" } ?? "—")
                    .font(.title2.weight(.semibold))
                    .monospacedDigit()
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(text)
        case .rectangular:
            VStack(alignment: .leading, spacing: 1) {
                Text(text).font(.headline)
                ForEach((glance?.rows ?? []).filter { !$0.urgent && $0.label != "Needs you" }.prefix(2), id: \.label) {
                    Text("\($0.label) \($0.value)").font(.caption).monospacedDigit()
                }
            }
            .lineLimit(1)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private var text: String {
        guard let glance else { return "Not connected" }
        return glance.stale ? "\(glance.headline) (old)" : glance.headline
    }
}

/// Live Activity face for the Lock Screen and the expanded island.
public struct FleetWatchCard: View {
    @Environment(\.look) private var look
    let glance: FfiFleetGlance
    let old: Bool

    public init(counters: FfiFleetCounters, old: Bool) {
        glance = fleetCountersGlance(counters: counters, now: 0)
        self.old = old
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: Metrics.row) {
            HStack {
                Text(glance.headline).font(.headline)
                Spacer()
                if old { Text("Not updating").font(.caption).foregroundStyle(look.palette.red) }
            }
            HStack(alignment: .top, spacing: Metrics.inline) {
                ForEach(glance.rows, id: \.label) { row in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(row.value)
                            .font(.title3.weight(.semibold))
                            .monospacedDigit()
                            .foregroundStyle(fleetRowTone(row: row)?.color(look.palette) ?? look.palette.foreground)
                        Text(row.label).font(.caption2).foregroundStyle(look.palette.mute)
                    }
                    .lineLimit(1)
                    .minimumScaleFactor(0.7)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .accessibilityElement(children: .combine)
                }
            }
        }
        .foregroundStyle(look.palette.foreground)
    }
}
