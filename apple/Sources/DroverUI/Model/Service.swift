// Protocol over `DroverFfiClient` so SwiftUI models stay thin and testable with in-memory fixtures.
import DroverFFI
import Foundation

/// Fleet maintenance operation exposed by Drover's `/api/v1/ops/*` endpoints.
public enum FleetOpKind: String, Sendable, CaseIterable, Identifiable {
    case housekeep
    case mirrorSync = "mirror-sync"
    case mirrorWatch = "mirror-watch"
    case jobsRun = "jobs-run"

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .housekeep: "Housekeep"
        case .mirrorSync: "Mirror Sync"
        case .mirrorWatch: "Mirror Watch"
        case .jobsRun: "Run Due Jobs"
        }
    }

    public var subtitle: String {
        switch self {
        case .housekeep: "Prune stale worktrees, logs, and orphaned state"
        case .mirrorSync: "Sync local Anvil repos with configured GitHub mirrors"
        case .mirrorWatch: "Check mirror drift and pull remote updates"
        case .jobsRun: "Trigger due scheduled ratchet and maintenance jobs"
        }
    }

    public var icon: String {
        switch self {
        case .housekeep: "sparkles"
        case .mirrorSync: "arrow.triangle.2.circlepath"
        case .mirrorWatch: "eye"
        case .jobsRun: "clock.arrow.circlepath"
        }
    }
}

/// Cancellable handle to a running live board stream subscription.
public protocol BoardSubscription: AnyObject, Sendable {
    func cancel()
}

extension Subscription: BoardSubscription {}

/// Thin Swift facade over `DroverFfiClient`; every HTTP/SSE/reducer concern stays in Rust.
public protocol BoardService: AnyObject, Sendable {
    var baseURLString: String { get }
    func currentState() -> FfiBoardState
    func moveToTopOrder(repo: String, issue: UInt64) -> [UInt64]
    func clearCache() throws
    func refresh(doneHours: UInt64, eventsLimit: UInt32) async throws -> FfiBoardState
    func subscribe(doneHours: UInt64, eventsLimit: UInt32, listener: BoardListener) throws -> (any BoardSubscription)?
    func health() async throws -> FfiHealth
    func laneTail(name: String, lines: UInt32?) async throws -> FfiLaneTail
    func askImage(id: String, name: String) async throws -> Data
    func petSheet(sheet: String) async throws -> Data
    func choosePet(agent: String, pet: String) async throws
    func addPetLink(link: String) async throws -> FfiShelfPet
    func addPetFile(id: String?, zip: Data) async throws -> FfiShelfPet
    func removePet(id: String) async throws
    func events(repo: String?, limit: UInt32?, beforeSeq: Int64?, kinds: [String]) async throws -> [FfiEventRecord]
    func repoPrs(repo: String, open: Bool) async throws -> [FfiHostPr]
    func prDiff(repo: String, number: UInt64) async throws -> String
    func setup(repo: String?) async throws -> FfiSetupSnapshot
    func answerAsk(id: String, choice: String, actor: String?) async throws -> FfiAskRecord
    func queueAdd(
        repo: String, issue: UInt64, spike: Bool, spikeTimeboxSecs: UInt64?, actor: String?, fromPr: UInt64?
    ) async throws -> FfiQueueEntry
    func markPrReady(repo: String, number: UInt64) async throws
    func queueRemove(repo: String, issue: UInt64) async throws -> Bool
    func queueReorder(repo: String, order: [UInt64], actor: String?) async throws -> Bool
    func queueSetBlockers(repo: String, issue: UInt64, blockers: [UInt64], actor: String?) async throws -> Bool
    func queueSetParked(repo: String, issue: UInt64, parked: Bool, actor: String?) async throws -> FfiQueueParkResult
    func laneStop(name: String, actor: String?) async throws -> FfiLaneActionResult
    func laneKill(name: String, actor: String?) async throws -> FfiLaneActionResult
    func laneControlBound(run: FfiRunBinding, kill: Bool, actor: String?) async throws -> FfiLaneActionResult
    func setRepoPaused(repo: String, paused: Bool, actor: String?) async throws -> FfiRepoStatus
    func drive(repo: String?) async throws -> [FfiDriveReport]
    func createIssue(
        repo: String, title: String, body: String, labels: [String], enqueue: Bool, actor: String?
    ) async throws -> FfiHostIssue
    func runOp(_ op: FleetOpKind, repo: String?, force: Bool?) async throws -> String
    func runJob(repo: String, job: String, force: Bool) async throws -> String
    func setMaxRetainedEvents(_ maxEvents: UInt32)
    func registerApns(token: Data, env: FfiApnsEnv, deviceId: String) async throws -> FfiApnsRegistration
    func registerApnsActivity(
        token: Data, env: FfiApnsEnv, deviceId: String, activity: FfiActivityToken
    ) async throws -> FfiApnsRegistration
    func unregisterApns(deviceId: String) async throws -> Bool
    func unregisterApnsActivity(deviceId: String, activity: FfiActivityToken?) async throws -> Bool
    func publishFleet(path: String?, now: Int64) async throws -> FfiFleetUpdate
}

public extension BoardService {
    func petSheet(sheet: String) async throws -> Data { throw FfiError.Http(status: 404, message: "") }
    func choosePet(agent: String, pet: String) async throws { throw FfiError.Http(status: 404, message: "") }
    func addPetLink(link: String) async throws -> FfiShelfPet { throw FfiError.Http(status: 404, message: "") }
    func addPetFile(id: String?, zip: Data) async throws -> FfiShelfPet { throw FfiError.Http(status: 404, message: "") }
    func removePet(id: String) async throws { throw FfiError.Http(status: 404, message: "") }
    func markPrReady(repo: String, number: UInt64) async throws {
        throw CocoaError(.featureUnsupported)
    }
    func setMaxRetainedEvents(_ maxEvents: UInt32) {}
    func registerApns(token: Data, env: FfiApnsEnv, deviceId: String) async throws -> FfiApnsRegistration {
        throw FfiError.Http(status: 404, message: "")
    }
    func registerApnsActivity(
        token: Data, env: FfiApnsEnv, deviceId: String, activity: FfiActivityToken
    ) async throws -> FfiApnsRegistration {
        throw FfiError.Http(status: 404, message: "")
    }
    func unregisterApns(deviceId: String) async throws -> Bool { false }
    func unregisterApnsActivity(deviceId: String, activity: FfiActivityToken?) async throws -> Bool { false }
    func publishFleet(path: String?, now: Int64) async throws -> FfiFleetUpdate {
        FfiFleetUpdate(glance: nil, changed: false)
    }
    func laneControlBound(run: FfiRunBinding, kill: Bool, actor: String?) async throws -> FfiLaneActionResult {
        guard runControllableAsSeen(run: run, lanes: currentState().snapshot.lanes) else {
            throw FfiError.Local(message: "\(run.name) changed since you opened it; check the lane and try again")
        }
        return kill ? try await laneKill(name: run.name, actor: actor) : try await laneStop(name: run.name, actor: actor)
    }
}

extension DroverFfiClient: BoardService {
    public var baseURLString: String { baseUrl() }
    public func currentState() -> FfiBoardState { state() }

    public func setMaxRetainedEvents(_ maxEvents: UInt32) {
        setMaxRetainedEvents(maxEvents: maxEvents)
    }

    public func subscribe(
        doneHours: UInt64,
        eventsLimit: UInt32,
        listener: BoardListener
    ) throws -> (any BoardSubscription)? {
        try subscribe(doneHours: doneHours, eventsLimit: eventsLimit, listener: listener) as Subscription
    }

    public func runOp(_ op: FleetOpKind, repo: String?, force: Bool?) async throws -> String {
        switch op {
        case .housekeep: try await opsHousekeep()
        case .mirrorSync: try await opsMirrorSync(repo: repo, force: force)
        case .mirrorWatch: try await opsMirrorWatch(repo: repo, force: force)
        case .jobsRun: try await opsJobsRun(repo: repo, force: force)
        }
    }
}

extension FfiBoardSnapshot {
    public static let empty = FfiBoardSnapshot(
        fetchedAt: 0,
        status: nil,
        stats: nil,
        queue: [],
        recentDone: [],
        doneHours: 24,
        lanes: [],
        asks: [],
        events: [],
        issues: [],
        setup: nil,
        jobs: nil
    )
}

extension FfiBoardState {
    public static let empty = FfiBoardState(
        revision: 0,
        connection: .disconnected,
        snapshot: .empty,
        stale: false,
        refreshNeeded: false,
        lastError: nil,
        sseReconnects: 0,
        lastEventId: nil
    )
}

extension FfiQueueEntry: @retroactive Identifiable {
    public var id: String { "\(repo)#\(issue)" }
}

extension FfiRecentDone: @retroactive Identifiable {
    public var id: String { "\(repo)#\(issue)-\(mergedAt)" }
}

extension FfiLaneInfo: @retroactive Identifiable {
    public var id: String { name }
}

extension FfiAskRecord: @retroactive Identifiable {}

extension FfiEventRecord: @retroactive Identifiable {
    public var id: Int64 { seq }
}

extension FfiRepoStatus: @retroactive Identifiable {
    public var id: String { name }
}

extension FfiFleetIssue: @retroactive Identifiable {
    public var id: String { "\(repo)#\(number)" }
}

extension FfiAccountSummary: @retroactive Identifiable {
    public var id: String { provider }
}

extension FfiAccountInfo: @retroactive Identifiable {
    public var id: String { name }
}

extension FfiUsageWindow: @retroactive Identifiable {
    public var id: String { label }
}

extension FfiRepoSetup: @retroactive Identifiable {
    public var id: String { repo }
}

extension FfiSetupGap: @retroactive Identifiable {}

extension FfiHeavyHolder: @retroactive Identifiable {
    public var id: String { "\(lane)-\(repo)-\(issue ?? 0)" }
}

extension FfiHostPr: @retroactive Identifiable {
    public var id: UInt64 { number }
}

extension FfiJobRecord: @retroactive Identifiable {
    public var id: String { "\(repo)/\(job)" }
}

extension FfiJobMetric: @retroactive Identifiable {
    public var id: String { name }
}
