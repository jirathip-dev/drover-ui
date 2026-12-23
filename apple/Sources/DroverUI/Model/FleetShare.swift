// Hands the board to the widgets: Rust writes the App Group file, and WidgetKit reloads when it changed.
import DroverFFI
import Foundation

#if os(iOS)
    import WidgetKit
#endif

/// Publishes the current board's totals to the App Group, one write at a time and only for the connected server.
@MainActor
@Observable
public final class FleetShare {
    public nonisolated static let group = "group.com.jirathip.drover"

    /// The shared snapshot file, or `nil` where the App Group is not available.
    public nonisolated static var sharedPath: String? {
        #if os(iOS)
            FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)?
                .appendingPathComponent("fleet.json").path
        #else
            nil
        #endif
    }

    public private(set) var latest: FfiFleetGlance?

    @ObservationIgnored private let path: String?
    @ObservationIgnored private let reload: @MainActor () -> Void
    @ObservationIgnored private var source: (any BoardService)?
    @ObservationIgnored private var queued = false
    @ObservationIgnored private var tail: Task<Void, Never>?

    public init(
        path: String? = FleetShare.sharedPath,
        reload: @escaping @MainActor () -> Void = FleetShare.reloadWidgets
    ) {
        self.path = path
        self.reload = reload
    }

    public static func reloadWidgets() {
        #if os(iOS)
            WidgetCenter.shared.reloadAllTimelines()
        #endif
    }

    /// Shares the board `service` holds when the write runs, so a burst of updates costs one write.
    public func publish(from service: any BoardService, then changed: @escaping @MainActor (FfiFleetCounters) -> Void) {
        source = service
        guard !queued else { return }
        queued = true
        enqueue { [weak self] in
            guard let self else { return }
            queued = false
            guard let source else { return }
            let update = try? await source.publishFleet(path: path, now: Self.now)
            guard self.source === source, let update, let glance = update.glance else { return }
            latest = glance
            if update.changed { reload() }
            changed(glance.counters)
        }
    }

    /// Shares counters a Live Activity push brought while the app was awake.
    public func record(_ counters: FfiFleetCounters) {
        guard let path, source != nil else { return }
        enqueue { [reload] in
            if (try? recordFleetPush(path: path, counters: counters, at: Self.now)) == true { reload() }
        }
    }

    /// Takes the server's numbers off every widget when the app leaves it.
    public func leave() {
        source = nil
        latest = nil
        // The next server's publish must queue behind this clear, not ride on a write queued before it.
        queued = false
        guard let path else { return }
        enqueue { [reload] in
            try? clearFleetSnapshot(path: path)
            reload()
        }
    }

    /// Waits for queued writes, so tests can observe the result.
    func idle() async {
        await tail?.value
    }

    private static var now: Int64 { Int64(Date().timeIntervalSince1970) }

    private func enqueue(_ work: @escaping @MainActor () async -> Void) {
        let before = tail
        tail = Task {
            await before?.value
            await work()
        }
    }
}
