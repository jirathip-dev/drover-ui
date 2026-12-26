// Registers this device's APNs and Live Activity tokens through Rust, and owns the pinned fleet watch.
import DroverFFI
import Foundation

/// The Live Activities of this app (`ActivityKit` on iOS, an in-memory fake in tests).
@MainActor
public protocol WatchHost: AnyObject {
    /// Whether iOS lets Drover show Live Activities.
    var allowed: Bool { get }
    /// Ids of the activities on screen now.
    var running: [String] { get }
    func start(_ counters: FfiFleetCounters) throws -> String
    func update(_ id: String, _ counters: FfiFleetCounters) async
    func end(_ id: String) async
}

/// Keeps the server's view of this device's push tokens in step with iOS, the settings and the current connection.
@MainActor
@Observable
public final class PushCoordinator {
    private enum Slot: Hashable {
        case alert
        case start
        case update(String)
    }

    private struct Job: Equatable {
        let token: Data
        let pinned: Bool
    }

    /// Whether remote alerts reach this device; `on` only after iOS, Apple and the server accepted it.
    public private(set) var status = FfiPushStatus(on: false, note: "Off")
    /// Why the watch cannot work or stays on screen, if there is something to say.
    public var watchNote: String? { watchBlocked ? "Turn on Live Activities for Drover in iOS Settings" : note }
    /// Whether iOS keeps Drover from showing Live Activities.
    public private(set) var watchBlocked = false
    private var note: String?
    public private(set) var pinned: Set<String>

    /// Asks Apple for the device token. Set by the iOS app, and absent where remote push is unsupported.
    @ObservationIgnored public var requestDeviceToken: (@MainActor () -> Void)? {
        didSet { if active { requestDeviceToken?() } }
    }
    @ObservationIgnored public var host: (any WatchHost)? {
        didSet {
            checkWatchAllowed()
            dropEnded()
        }
    }

    private static let deviceKey = "drover.push.device"
    private static let registeredKey = "drover.push.registered"
    private static let pinnedKey = "drover.push.pinned"
    private static let heldKey = "drover.push.held"

    @ObservationIgnored private let env: FfiApnsEnv
    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private var service: (any BoardService)?
    @ObservationIgnored private var wanted = false
    @ObservationIgnored private var permitted: Bool?
    @ObservationIgnored private var deviceToken: Data?
    @ObservationIgnored private var appleError: String?
    @ObservationIgnored private var startToken: Data?
    @ObservationIgnored private var updateTokens: [String: Data] = [:]
    /// Activities whose token the server may still hold, kept across launches.
    @ObservationIgnored private var held: Set<String> {
        didSet { if held != oldValue { defaults.set(held.sorted(), forKey: Self.heldKey) } }
    }
    /// Held activities that are over; the server is told until it confirms.
    @ObservationIgnored private var ended: Set<String> = []
    @ObservationIgnored private var settled: [Slot: Job] = [:]
    @ObservationIgnored private var alertReply: FfiApnsRegistration?
    @ObservationIgnored private var alertError: FfiError?
    @ObservationIgnored private var served: [String: Bool] = [:]
    @ObservationIgnored private var latest: FfiFleetCounters?
    /// Whether `latest` arrived since the app last came forward; a push may have drawn newer numbers than older ones.
    @ObservationIgnored private var current = false
    @ObservationIgnored private var tail: Task<Void, Never>?
    /// The last removal sent to each server left, by URL.
    @ObservationIgnored private var removals: [String: Task<Void, Never>] = [:]

    public init(env: FfiApnsEnv = PushCoordinator.buildEnv, defaults: UserDefaults = .standard) {
        self.env = env
        self.defaults = defaults
        pinned = Set(defaults.stringArray(forKey: Self.pinnedKey) ?? [])
        held = Set(defaults.stringArray(forKey: Self.heldKey) ?? [])
    }

    /// Apple push service this build's tokens belong to.
    public nonisolated static var buildEnv: FfiApnsEnv {
        #if targetEnvironment(simulator)
            return .sandbox
        #else
            let profile = Bundle.main.url(forResource: "embedded", withExtension: "mobileprovision")
            return apnsEnv(profile: profile.flatMap { try? Data(contentsOf: $0) })
        #endif
    }

    public var supported: Bool { requestDeviceToken != nil }
    public var canWatch: Bool { host != nil }
    public var isPinned: Bool { !pinned.isEmpty }

    /// A stable random id for this install; it names the device to the server and nothing else.
    public var deviceID: String {
        if let known = defaults.string(forKey: Self.deviceKey) { return known }
        let fresh = UUID().uuidString.lowercased()
        defaults.set(fresh, forKey: Self.deviceKey)
        return fresh
    }

    private var active: Bool { wanted && permitted == true }

    private var registered: Bool {
        get { defaults.bool(forKey: Self.registeredKey) }
        set { defaults.set(newValue, forKey: Self.registeredKey) }
    }

    // MARK: - Connection and settings

    /// Moves to another server, or to none, removing this device from the one it leaves.
    public func attach(_ next: (any BoardService)?) {
        guard next !== service else { return }
        let old = service
        service = next
        settled = [:]
        served = [:]
        alertReply = nil
        alertError = nil
        latest = nil
        current = false
        if let old, old.baseURLString != next?.baseURLString { leave(old) }
        if let next, let removal = removals[next.baseURLString] {
            enqueue { await removal.value }
        }
        sync()
    }

    private func leave(_ old: any BoardService) {
        let before = tail
        tail = nil
        if registered || !held.isEmpty {
            registered = false
            let device = deviceID
            removals[old.baseURLString] = Task { [weak self] in
                await before?.value
                _ = try? await old.unregisterApns(deviceId: device)
                _ = try? await old.unregisterApnsActivity(deviceId: device, activity: nil)
                self?.repeatRegistration(after: old)
            }
        }
        updateTokens = [:]
        held = []
        ended = []
        setPinned([])
        note = nil
        for id in host?.running ?? [] {
            Task { await host?.end(id) }
        }
    }

    /// Registers again once a removal is through, because another URL may reach the same server. A connection to the
    /// same URL already waited for it.
    private func repeatRegistration(after old: any BoardService) {
        guard let service, service.baseURLString != old.baseURLString else { return }
        enqueue { [weak self] in
            guard let self, self.service === service else { return }
            settled = [:]
            await register(with: service)
        }
    }

    /// Applies the alert toggle and the permission iOS reports.
    public func setAlerts(wanted: Bool, permitted: Bool) {
        let wasActive = active
        self.wanted = wanted
        self.permitted = permitted
        if active, !wasActive { requestDeviceToken?() }
        sync()
    }

    /// Registers everything the server has not confirmed; `again`, on coming forward, also repeats what it has,
    /// retries a failed Apple registration and drops pins that ended meanwhile.
    public func sync(again: Bool = false) {
        if again {
            settled = [:]
            current = false
            checkWatchAllowed()
            dropEnded()
            if active, deviceToken == nil { requestDeviceToken?() }
        }
        refreshStatus()
        guard let service else { return }
        enqueue { [weak self] in
            await self?.withdraw(from: service)
            await self?.releaseEnded(on: service)
            await self?.register(with: service)
        }
    }

    /// Waits for queued registrations, so tests can observe the result.
    func idle() async {
        await tail?.value
    }

    // MARK: - Tokens from Apple

    public func received(deviceToken token: Data) {
        deviceToken = token
        appleError = nil
        sync()
    }

    public func deviceTokenFailed(_ reason: String) {
        deviceToken = nil
        appleError = reason
        refreshStatus()
    }

    public func received(startToken token: Data) {
        startToken = token
        sync()
    }

    public func received(updateToken token: Data, activity id: String) {
        updateTokens[id] = token
        sync()
    }

    /// Whether the server sends the updates of this activity, or `nil` before it has answered.
    public func isServed(_ id: String) -> Bool? { served[id] }

    public func activityEnded(_ id: String) {
        if pinned.contains(id) { held.insert(id) }
        setPinned(pinned.subtracting([id]))
        if pinned.isEmpty { note = nil }
        served[id] = nil
        settled[.update(id)] = nil
        updateTokens[id] = nil
        guard held.contains(id) else { return }
        ended.insert(id)
        guard let service else { return }
        enqueue { [weak self] in await self?.releaseEnded(on: service) }
    }

    // MARK: - Pin Watch

    /// Asks iOS again whether Drover may show Live Activities.
    public func checkWatchAllowed() {
        watchBlocked = host?.allowed == false
    }

    /// Puts the fleet on the Lock Screen, or keeps the activity an alert already started.
    public func pin(_ counters: FfiFleetCounters) {
        guard let host else { return }
        checkWatchAllowed()
        note = nil
        if let id = host.running.first {
            setPinned([id])
            sync()
            return
        }
        guard !watchBlocked else { return }
        do {
            setPinned([try host.start(counters)])
        } catch {
            note = error.localizedDescription
        }
    }

    /// Removes the pinned watch, or hands it back to the server while something still needs the owner.
    public func unpin() {
        let ids = pinned
        setPinned([])
        note = nil
        for id in ids where host?.running.contains(id) == true {
            if served[id] == true, latest.map(fleetNeedsOwner) == true {
                note = "Stays until nothing needs you"
                sync()
            } else {
                finish(id)
            }
        }
    }

    /// Redraws activities the server cannot update while the app has a live board. `redraw` says that the pets or their age changed.
    public func fleetChanged(_ counters: FfiFleetCounters, redraw: Bool = false) {
        guard counters != latest || !current || redraw else { return }
        latest = counters
        current = true
        for id in host?.running ?? [] where served[id] == false { draw(counters, on: id) }
    }

    private func draw(_ counters: FfiFleetCounters, on id: String) {
        if !pinned.contains(id), !fleetNeedsOwner(counters: counters) {
            finish(id)
        } else {
            Task { await host?.update(id, counters) }
        }
    }

    /// Forgets activities that ended while the app could not see it, here and on the server.
    private func dropEnded() {
        guard let host else { return }
        for id in pinned.union(held).subtracting(host.running) { activityEnded(id) }
    }

    private func finish(_ id: String) {
        Task { await host?.end(id) }
        activityEnded(id)
    }

    private func setPinned(_ ids: Set<String>) {
        guard ids != pinned else { return }
        pinned = ids
        defaults.set(ids.sorted(), forKey: Self.pinnedKey)
    }

    // MARK: - Server calls, one at a time

    private func enqueue(_ work: @escaping @MainActor () async -> Void) {
        let before = tail
        tail = Task {
            await before?.value
            await work()
        }
    }

    private func job(for slot: Slot) -> Job? {
        switch slot {
        case .alert: active ? deviceToken.map { Job(token: $0, pinned: false) } : nil
        case .start: active && host?.allowed == true ? startToken.map { Job(token: $0, pinned: false) } : nil
        case .update(let id): updateTokens[id].map { Job(token: $0, pinned: pinned.contains(id)) }
        }
    }

    private func register(with service: any BoardService) async {
        for slot in [.alert, .start] + updateTokens.keys.sorted().map(Slot.update) {
            guard self.service === service else { return }
            guard let job = job(for: slot), settled[slot] != job else { continue }
            if case .update(let id) = slot { held.insert(id) } else { registered = true }
            do {
                let reply = try await send(job, slot, to: service)
                guard self.service === service else { return }
                settled[slot] = job
                record(slot, reply: reply, error: nil)
            } catch {
                guard self.service === service else { return }
                record(slot, reply: nil, error: error as? FfiError ?? .Local(message: error.localizedDescription))
            }
        }
    }

    private func send(_ job: Job, _ slot: Slot, to service: any BoardService) async throws -> FfiApnsRegistration {
        let activity: FfiActivityToken
        switch slot {
        case .alert:
            return try await service.registerApns(token: job.token, env: env, deviceId: deviceID)
        case .start: activity = .start
        case .update(let id): activity = .update(activityId: id, pinned: job.pinned)
        }
        return try await service.registerApnsActivity(
            token: job.token, env: env, deviceId: deviceID, activity: activity
        )
    }

    private func record(_ slot: Slot, reply: FfiApnsRegistration?, error: FfiError?) {
        switch slot {
        case .alert:
            alertReply = reply
            alertError = error
            refreshStatus()
        case .start: break
        case .update(let id):
            guard updateTokens[id] != nil else { return }
            let on = reply.map { $0.registered && $0.enabled } ?? false
            let wasUnserved = served.updateValue(on, forKey: id) == false
            if pinned.contains(id) { note = on ? nil : "Updates only while Drover is open" }
            guard !on, !wasUnserved, current, let latest, host?.running.contains(id) == true else { return }
            draw(latest, on: id)
        }
    }

    /// Stops alerts and new activities once the owner or iOS turns them off, retrying until the server hears it.
    private func withdraw(from service: any BoardService) async {
        guard permitted != nil, !active, registered, self.service === service else { return }
        settled[.alert] = nil
        settled[.start] = nil
        alertReply = nil
        alertError = nil
        do {
            _ = try await service.unregisterApns(deviceId: deviceID)
            _ = try await service.unregisterApnsActivity(deviceId: deviceID, activity: .start)
            if self.service === service, !active { registered = false }
        } catch {
            return
        }
    }

    /// Removes ended activities from the server, keeping those it did not confirm for the next sync.
    private func releaseEnded(on service: any BoardService) async {
        for id in ended.sorted() {
            guard self.service === service else { return }
            let activity = FfiActivityToken.update(activityId: id, pinned: false)
            guard (try? await service.unregisterApnsActivity(deviceId: deviceID, activity: activity)) != nil,
                self.service === service
            else { return }
            ended.remove(id)
            held.remove(id)
        }
    }

    private func refreshStatus() {
        guard service != nil || !wanted else {
            status = FfiPushStatus(on: false, note: "Connect to a server first")
            return
        }
        status = pushStatus(
            wanted: wanted, permitted: permitted == true, hasToken: deviceToken != nil,
            appleError: appleError, reply: alertReply, error: alertError
        )
    }
}
