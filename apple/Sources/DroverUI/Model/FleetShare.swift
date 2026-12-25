// Hands the board to the widgets: Rust writes the App Group file, and WidgetKit reloads when it changed.
import DroverFFI
import Foundation

#if os(iOS)
    import WidgetKit
#endif

/// A still pet for widgets, and the picture it was drawn from.
public struct FleetStill: Sendable {
    let picture: FfiPicture
    let png: Data
}

private struct FleetCell: Hashable {
    let picture: FfiPicture
    let row: UInt32
}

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
    /// Pictures still downloading or being drawn. They run beside the writes, so a slow server holds up no number.
    @ObservationIgnored private var drawing: [FleetCell: Task<Void, Never>] = [:]
    @ObservationIgnored private var drawn: [(still: FleetStill, row: UInt32)] = []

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
    /// `still` draws a pet that widgets have no picture of yet, however long it takes. `changed` also hears when only the pets or their age changed.
    public func publish(
        from service: any BoardService,
        still: @escaping @MainActor (FfiPicture, UInt32) async -> FleetStill? = { _, _ in nil },
        then changed: @escaping @MainActor (FfiFleetCounters, Bool) -> Void
    ) {
        source = service
        guard !queued else { return }
        queued = true
        enqueue { [weak self] in
            guard let self else { return }
            queued = false
            guard let source else { return }
            let update = try? await source.publishFleet(path: path, now: Self.now)
            guard self.source === source, let update, let glance = update.glance else { return }
            let moved = latest.map {
                $0.lanes != glance.lanes || (update.changed && $0.updatedAt != glance.updatedAt)
            } ?? false
            latest = glance
            if update.changed { reload() }
            changed(glance.counters, moved)
            draw(glance.lanes, from: source, still: still, then: changed)
        }
    }

    /// Starts the pictures widgets miss, from the files on disk because saving one picture deletes those no lane uses.
    /// Each one joins the write queue only once it is drawn.
    private func draw(
        _ lanes: [FfiFleetPet], from service: any BoardService,
        still: @escaping @MainActor (FfiPicture, UInt32) async -> FleetStill?,
        then changed: @escaping @MainActor (FfiFleetCounters, Bool) -> Void
    ) {
        guard let path else { return }
        let missing = Set(lanes.map { FleetCell(picture: $0.picture, row: $0.row) })
            .filter { fleetPicture(path: path, picture: $0.picture, row: $0.row) == nil }
        for cell in missing where drawing[cell] == nil {
            drawing[cell] = Task { [weak self] in
                let still = await still(cell.picture, cell.row)
                guard let self, !Task.isCancelled else { return }
                drawing[cell] = nil
                guard let still else { return }
                drawn.append((still, cell.row))
                if drawn.count == 1 { enqueue { [weak self] in self?.keep(path, from: service, then: changed) } }
            }
        }
    }

    /// Saves every picture drawn so far, so a burst of them costs one reload.
    private func keep(
        _ path: String, from service: any BoardService, then changed: @MainActor (FfiFleetCounters, Bool) -> Void
    ) {
        let ready = drawn
        drawn = []
        guard source === service else { return }
        var wrote = false
        for (still, row) in ready where fleetPicture(path: path, picture: still.picture, row: row) == nil {
            wrote = (try? keepFleetPicture(path: path, picture: still.picture, row: row, png: still.png)) != nil || wrote
        }
        guard wrote, let latest else { return }
        reload()
        changed(latest.counters, true)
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
        drawing.values.forEach { $0.cancel() }
        drawing = [:]
        drawn = []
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

    /// Waits for the pictures being drawn too.
    func settled() async {
        await idle()
        while let task = drawing.values.first {
            await task.value
            await idle()
        }
        // The last picture can queue its write while the loop waits for an earlier one.
        await idle()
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
