// WidgetKit entry point: the fleet widget and the fleet Live Activity, both drawn by `DroverUI`.
import ActivityKit
import DroverFFI
import DroverUI
import SwiftUI
import WidgetKit

@main
internal struct DroverWidgets: WidgetBundle {
    internal var body: some Widget {
        FleetWidget()
        FleetWatchWidget()
    }
}

internal struct FleetEntry: TimelineEntry {
    internal let date: Date
    internal let glance: FfiFleetGlance?

    internal static func read(at date: Date = .now) -> FleetEntry {
        let now = Int64(date.timeIntervalSince1970)
        return FleetEntry(date: date, glance: FleetShare.sharedPath.flatMap { fleetGlance(path: $0, now: now) })
    }

    internal static var sample: FleetEntry {
        let counters = FfiFleetCounters(openAsks: 1, activeLanes: 3, checking: 1, diskFreeGb: 120, alerts: 0)
        let now = Date.now
        return FleetEntry(
            date: now, glance: fleetCountersGlance(counters: counters, now: Int64(now.timeIntervalSince1970))
        )
    }
}

internal struct FleetProvider: TimelineProvider {
    private static let refresh: TimeInterval = 15 * 60

    internal func placeholder(in context: Context) -> FleetEntry { .sample }

    internal func getSnapshot(in context: Context, completion: @escaping (FleetEntry) -> Void) {
        completion(context.isPreview ? .sample : .read())
    }

    internal func getTimeline(in context: Context, completion: @escaping (Timeline<FleetEntry>) -> Void) {
        let entries = [0, 1, 2].map { FleetEntry.read(at: .now.addingTimeInterval($0 * Self.refresh)) }
        completion(Timeline(entries: entries, policy: .after(.now.addingTimeInterval(Self.refresh))))
    }
}

internal struct FleetWidget: Widget {
    internal var body: some WidgetConfiguration {
        StaticConfiguration(kind: "fleet", provider: FleetProvider()) { entry in
            FleetWidgetFace(glance: entry.glance)
                .fleetLook()
                .containerBackground(.background, for: .widget)
        }
        .configurationDisplayName("Fleet")
        .description("Open questions, live lanes, checks and free disk.")
        .supportedFamilies([
            .systemSmall, .systemMedium, .accessoryInline, .accessoryCircular, .accessoryRectangular,
        ])
    }
}

internal struct FleetWidgetFace: View {
    @Environment(\.widgetFamily) private var family
    internal let glance: FfiFleetGlance?

    internal var body: some View {
        face.widgetURL(glance?.rows.first.flatMap { URL(string: $0.url) })
    }

    @ViewBuilder private var face: some View {
        switch family {
        case .accessoryInline: FleetAccessory(glance: glance, shape: .inline)
        case .accessoryCircular: FleetAccessory(glance: glance, shape: .circular)
        case .accessoryRectangular: FleetAccessory(glance: glance, shape: .rectangular)
        case .systemMedium: FleetHome(glance: glance, wide: true)
        default: FleetHome(glance: glance, wide: false)
        }
    }
}

internal struct FleetWatchWidget: Widget {
    private static let status = URL(string: "drover://status")

    internal var body: some WidgetConfiguration {
        ActivityConfiguration(for: DroverActivityAttributes.self) { context in
            FleetWatchCard(counters: context.state.counters, old: context.isStale)
                .padding()
                .fleetLook()
                .widgetURL(Self.status)
        } dynamicIsland: { context in
            DynamicIsland {
                DynamicIslandExpandedRegion(.bottom) {
                    FleetWatchCard(counters: context.state.counters, old: context.isStale).fleetLook()
                }
            } compactLeading: {
                Image(systemName: "exclamationmark.bubble")
            } compactTrailing: {
                Text("\(context.state.openAsks)").monospacedDigit()
            } minimal: {
                Text("\(context.state.openAsks)").monospacedDigit()
            }
            .widgetURL(Self.status)
        }
    }
}
