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
    internal let path: String?

    internal static func read(at date: Date = .now) -> FleetEntry {
        let now = Int64(date.timeIntervalSince1970)
        let path = FleetShare.sharedPath
        return FleetEntry(date: date, glance: path.flatMap { fleetGlance(path: $0, now: now) }, path: path)
    }

    internal static var sample: FleetEntry {
        let now = Date.now
        return FleetEntry(date: now, glance: .sample(now: now), path: nil)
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
            FleetWidgetFace(glance: entry.glance, path: entry.path)
                .fleetLook()
                .containerBackground(.background, for: .widget)
        }
        .configurationDisplayName("Fleet")
        .description("What needs you, and the lanes at work.")
        .supportedFamilies([
            .systemSmall, .systemMedium, .accessoryInline, .accessoryCircular, .accessoryRectangular,
        ])
    }
}

internal struct FleetWidgetFace: View {
    @Environment(\.widgetFamily) private var family
    internal let glance: FfiFleetGlance?
    internal let path: String?

    internal var body: some View {
        face.widgetURL(glance.flatMap { URL(string: $0.url) })
    }

    @ViewBuilder private var face: some View {
        switch family {
        case .accessoryInline: FleetAccessory(glance: glance, path: path, shape: .inline)
        case .accessoryCircular: FleetAccessory(glance: glance, path: path, shape: .circular)
        case .accessoryRectangular: FleetAccessory(glance: glance, path: path, shape: .rectangular)
        case .systemMedium: FleetHome(glance: glance, path: path, wide: true)
        default: FleetHome(glance: glance, path: path, wide: false)
        }
    }
}

internal struct FleetWatchWidget: Widget {
    private static func glance(_ state: DroverActivityAttributes.ContentState) -> FfiFleetGlance {
        fleetWatchGlance(path: FleetShare.sharedPath, counters: state.counters, now: Int64(Date.now.timeIntervalSince1970))
    }

    internal var body: some WidgetConfiguration {
        ActivityConfiguration(for: DroverActivityAttributes.self) { context in
            let glance = Self.glance(context.state)
            FleetWatchCard(glance: glance, path: FleetShare.sharedPath, old: context.isStale)
                .padding()
                .fleetLook()
                .widgetURL(URL(string: glance.url))
        } dynamicIsland: { context in
            let glance = Self.glance(context.state)
            let path = FleetShare.sharedPath
            return DynamicIsland {
                DynamicIslandExpandedRegion(.bottom) {
                    FleetWatchCard(glance: glance, path: path, old: context.isStale).fleetLook()
                }
            } compactLeading: {
                FleetIsland(glance: glance, path: path, side: .leading).fleetLook()
            } compactTrailing: {
                FleetIsland(glance: glance, path: path, side: .trailing).fleetLook()
            } minimal: {
                FleetIsland(glance: glance, path: path, side: .alone).fleetLook()
            }
            .widgetURL(URL(string: glance.url))
        }
    }
}
