// Rich offline fixture `BoardService` for `-fixtures`, Demo Mode, Xcode Previews, and Swift Testing.
import DroverFFI
import Foundation

/// In-memory mutable fixture service exercising every Web-parity surface without a live server.
public final class FixtureBoardService: BoardService, @unchecked Sendable {
    private final class FixtureSubscription: BoardSubscription, @unchecked Sendable {
        private let onCancel: @Sendable () -> Void
        private let lock = NSLock()
        private var cancelled = false

        init(onCancel: @escaping @Sendable () -> Void) {
            self.onCancel = onCancel
        }

        func cancel() {
            let shouldCancel = lock.withLock {
                guard !cancelled else { return false }
                cancelled = true
                return true
            }
            if shouldCancel { onCancel() }
        }
    }

    public let baseURLString: String = "https://drover.demo.local"
    private let lock = NSLock()
    private var state: FfiBoardState
    private var nextIssueNum: UInt64 = 104
    private var listener: BoardListener?
    private var listenerToken: UInt64 = 0
    private var subscribeCalls: Int = 0

    public var subscribeCount: Int {
        lock.withLock { subscribeCalls }
    }

    public init(state: FfiBoardState = FixtureData.initialState) {
        self.state = state
    }

    public func currentState() -> FfiBoardState {
        lock.withLock { state }
    }

    public func moveToTopOrder(repo: String, issue: UInt64) -> [UInt64] {
        lock.withLock {
            let rest = state.snapshot.queue
                .filter { $0.repo == repo && $0.issue != issue }
                .sorted { $0.position < $1.position }
                .map(\.issue)
            return [issue] + rest
        }
    }

    public func clearCache() throws {}

    public func refresh(doneHours: UInt64, eventsLimit: UInt32) async throws -> FfiBoardState {
        lock.withLock {
            let snap = state.snapshot
            let updatedSnap = FfiBoardSnapshot(
                fetchedAt: snap.fetchedAt,
                status: snap.status,
                stats: snap.stats,
                queue: snap.queue,
                recentDone: snap.recentDone,
                doneHours: doneHours,
                lanes: snap.lanes,
                asks: snap.asks,
                events: Array(snap.events.prefix(Int(eventsLimit))),
                issues: snap.issues,
                setup: snap.setup, jobs: snap.jobs
            )
            state = FfiBoardState(
                revision: state.revision &+ 1,
                connection: .live,
                snapshot: updatedSnap,
                stale: false,
                refreshNeeded: false,
                lastError: nil,
                sseReconnects: state.sseReconnects,
                lastEventId: state.lastEventId
            )
            return state
        }
    }

    public func subscribe(
        doneHours: UInt64,
        eventsLimit: UInt32,
        listener: BoardListener
    ) throws -> (any BoardSubscription)? {
        let (token, current): (UInt64, FfiBoardState) = lock.withLock {
            subscribeCalls += 1
            listenerToken &+= 1
            self.listener = listener
            return (listenerToken, state)
        }
        listener.onConnection(state: .live)
        listener.onState(state: current)
        return FixtureSubscription { [weak self] in
            self?.lock.withLock {
                if self?.listenerToken == token {
                    self?.listener = nil
                }
            }
        }
    }

    /// Applies a snapshot mutation and pushes the resulting state to the active live listener, if any.
    public func pushSnapshot(_ transform: (FfiBoardSnapshot) -> FfiBoardSnapshot) {
        let (activeListener, updatedState): (BoardListener?, FfiBoardState) = lock.withLock {
            mutateSnapshot(transform)
            return (listener, state)
        }
        activeListener?.onState(state: updatedState)
    }

    public func health() async throws -> FfiHealth {
        FfiHealth(ok: true, version: "0.9.4", sha: "915c9e7")
    }

    public func laneTail(name: String, lines: UInt32?) async throws -> FfiLaneTail {
        FfiLaneTail(name: name, tail: FixtureData.sampleLaneTail(for: name))
    }

    public func askImage(id: String, name: String) async throws -> Data {
        FixtureData.samplePngData
    }

    public func events(repo: String?, limit: UInt32?, beforeSeq: Int64?, kinds: [String]) async throws -> [FfiEventRecord] {
        let base = FixtureData.olderEvents
        return base.filter { ev in
            if let repo, ev.repo != repo { return false }
            if let beforeSeq, ev.seq >= beforeSeq { return false }
            if !kinds.isEmpty && !kinds.contains(ev.kind) { return false }
            return true
        }
    }

    public func repoPrs(repo: String, open: Bool) async throws -> [FfiHostPr] {
        FixtureData.samplePrs.filter { $0.url.contains(repo) || repo == "drover-ui" }
    }

    public func prDiff(repo: String, number: UInt64) async throws -> String {
        FixtureData.samplePrDiff
    }

    public func setup(repo: String?) async throws -> FfiSetupSnapshot {
        let all = lock.withLock { state.snapshot.setup } ?? FixtureData.sampleSetup
        guard let repo else { return all }
        return FfiSetupSnapshot(repos: all.repos.filter { $0.repo == repo })
    }

    public func answerAsk(id: String, choice: String, actor: String?) async throws -> FfiAskRecord {
        mutateAndNotify {
            var asks = state.snapshot.asks
            var record = asks.first(where: { $0.id == id })
                ?? FfiAskRecord(
                    id: id, repo: "drover-ui", issue: 51, kind: "approval", question: "",
                    options: [], status: "answered", answer: choice, answeredBy: actor,
                    createdAt: 1_797_750_000, answeredAt: 1_797_753_500, images: []
                )
            record = FfiAskRecord(
                id: record.id, repo: record.repo, issue: record.issue, kind: record.kind,
                question: record.question, options: record.options, status: "answered",
                answer: choice, answeredBy: actor, createdAt: record.createdAt,
                answeredAt: 1_797_753_500, images: record.images
            )
            asks.removeAll { $0.id == id }
            mutateSnapshot { snap in
                FfiBoardSnapshot(
                    fetchedAt: snap.fetchedAt, status: snap.status, stats: snap.stats,
                    queue: snap.queue, recentDone: snap.recentDone, doneHours: snap.doneHours,
                    lanes: snap.lanes, asks: asks, events: snap.events, issues: snap.issues, setup: snap.setup, jobs: snap.jobs
                )
            }
            return record
        }
    }

    public func queueAdd(
        repo: String, issue: UInt64, spike: Bool, spikeTimeboxSecs: UInt64?, actor: String?, fromPr: UInt64?
    ) async throws -> FfiQueueEntry {
        mutateAndNotify {
            let entry = FfiQueueEntry(
                repo: repo, issue: issue, position: Int64(state.snapshot.queue.count),
                stage: spike ? .spike : .queued, round: 0, blockedBy: [], lane: nil,
                prNumber: nil, prUrl: nil, issueUrl: "https://anvil.local/\(repo)/issues/\(issue)",
                title: state.snapshot.issues.first(where: { $0.repo == repo && $0.number == issue })?.title ?? "Issue #\(issue)",
                headSha: nil, failedHeads: [], lastVerdict: nil, waiting: nil,
                updatedAt: 1_797_753_500, isSpike: spike
            )
            mutateSnapshot { snap in
                FfiBoardSnapshot(
                    fetchedAt: snap.fetchedAt, status: snap.status, stats: snap.stats,
                    queue: snap.queue + [entry], recentDone: snap.recentDone, doneHours: snap.doneHours,
                    lanes: snap.lanes, asks: snap.asks, events: snap.events, issues: snap.issues, setup: snap.setup, jobs: snap.jobs
                )
            }
            return entry
        }
    }

    public func queueRemove(repo: String, issue: UInt64) async throws -> Bool {
        mutateAndNotify {
            let before = state.snapshot.queue.count
            let next = state.snapshot.queue.filter { !($0.repo == repo && $0.issue == issue) }
            mutateSnapshot { snap in
                FfiBoardSnapshot(
                    fetchedAt: snap.fetchedAt, status: snap.status, stats: snap.stats,
                    queue: next, recentDone: snap.recentDone, doneHours: snap.doneHours,
                    lanes: snap.lanes, asks: snap.asks, events: snap.events, issues: snap.issues, setup: snap.setup, jobs: snap.jobs
                )
            }
            return next.count != before
        }
    }

    public func queueReorder(repo: String, order: [UInt64], actor: String?) async throws -> Bool {
        mutateAndNotify {
            let posByIssue = Dictionary(uniqueKeysWithValues: order.enumerated().map { ($1, Int64($0)) })
            let next = state.snapshot.queue.map { entry -> FfiQueueEntry in
                guard entry.repo == repo, let pos = posByIssue[entry.issue] else { return entry }
                return FfiQueueEntry(
                    repo: entry.repo, issue: entry.issue, position: pos, stage: entry.stage,
                    round: entry.round, blockedBy: entry.blockedBy, lane: entry.lane,
                    prNumber: entry.prNumber, prUrl: entry.prUrl, issueUrl: entry.issueUrl,
                    title: entry.title, headSha: entry.headSha, failedHeads: entry.failedHeads,
                    lastVerdict: entry.lastVerdict, waiting: entry.waiting,
                    updatedAt: entry.updatedAt, isSpike: entry.isSpike
                )
            }.sorted { ($0.repo, $0.position, $0.issue) < ($1.repo, $1.position, $1.issue) }
            mutateSnapshot { snap in
                FfiBoardSnapshot(
                    fetchedAt: snap.fetchedAt, status: snap.status, stats: snap.stats,
                    queue: next, recentDone: snap.recentDone, doneHours: snap.doneHours,
                    lanes: snap.lanes, asks: snap.asks, events: snap.events, issues: snap.issues, setup: snap.setup, jobs: snap.jobs
                )
            }
            return true
        }
    }

    public func queueSetBlockers(repo: String, issue: UInt64, blockers: [UInt64], actor: String?) async throws -> Bool {
        mutateAndNotify {
            let next = state.snapshot.queue.map { entry -> FfiQueueEntry in
                guard entry.repo == repo && entry.issue == issue else { return entry }
                return FfiQueueEntry(
                    repo: entry.repo, issue: entry.issue, position: entry.position, stage: entry.stage,
                    round: entry.round, blockedBy: blockers, lane: entry.lane,
                    prNumber: entry.prNumber, prUrl: entry.prUrl, issueUrl: entry.issueUrl,
                    title: entry.title, headSha: entry.headSha, failedHeads: entry.failedHeads,
                    lastVerdict: entry.lastVerdict, waiting: entry.waiting,
                    updatedAt: entry.updatedAt, isSpike: entry.isSpike
                )
            }
            mutateSnapshot { snap in
                FfiBoardSnapshot(
                    fetchedAt: snap.fetchedAt, status: snap.status, stats: snap.stats,
                    queue: next, recentDone: snap.recentDone, doneHours: snap.doneHours,
                    lanes: snap.lanes, asks: snap.asks, events: snap.events, issues: snap.issues, setup: snap.setup, jobs: snap.jobs
                )
            }
            return true
        }
    }

    public func queueSetParked(
        repo: String, issue: UInt64, parked: Bool, actor: String?
    ) async throws -> FfiQueueParkResult {
        mutateAndNotify {
            let next = state.snapshot.queue.map { entry -> FfiQueueEntry in
                guard entry.repo == repo && entry.issue == issue else { return entry }
                return FfiQueueEntry(
                    repo: entry.repo, issue: entry.issue, position: entry.position,
                    stage: parked ? .parked : .queued, round: entry.round, blockedBy: entry.blockedBy,
                    lane: entry.lane, prNumber: entry.prNumber, prUrl: entry.prUrl, issueUrl: entry.issueUrl,
                    title: entry.title, headSha: entry.headSha, failedHeads: entry.failedHeads,
                    lastVerdict: entry.lastVerdict, waiting: entry.waiting,
                    updatedAt: entry.updatedAt, isSpike: entry.isSpike
                )
            }
            mutateSnapshot { snap in
                FfiBoardSnapshot(
                    fetchedAt: snap.fetchedAt, status: snap.status, stats: snap.stats,
                    queue: next, recentDone: snap.recentDone, doneHours: snap.doneHours,
                    lanes: snap.lanes, asks: snap.asks, events: snap.events, issues: snap.issues, setup: snap.setup, jobs: snap.jobs
                )
            }
            return FfiQueueParkResult(ok: true, parked: parked, changed: true)
        }
    }

    public func laneStop(name: String, actor: String?) async throws -> FfiLaneActionResult {
        FfiLaneActionResult(ok: true, name: name, action: "stop")
    }

    public func laneKill(name: String, actor: String?) async throws -> FfiLaneActionResult {
        mutateAndNotify {
            let nextLanes = state.snapshot.lanes.map { lane -> FfiLaneInfo in
                guard lane.name == name else { return lane }
                return FfiLaneInfo(
                    name: lane.name, repo: lane.repo, issue: lane.issue, role: lane.role,
                    state: "killed", cwd: lane.cwd, exit: 137, acp: lane.acp, account: lane.account,
                    model: lane.model, effort: lane.effort, since: lane.since, tokS: nil,
                    rssBytes: nil, cpuPct: nil, branch: lane.branch, prNumber: lane.prNumber, isLive: false,
                    modelName: lane.modelName
                )
            }
            mutateSnapshot { snap in
                FfiBoardSnapshot(
                    fetchedAt: snap.fetchedAt, status: snap.status, stats: snap.stats,
                    queue: snap.queue, recentDone: snap.recentDone, doneHours: snap.doneHours,
                    lanes: nextLanes, asks: snap.asks, events: snap.events, issues: snap.issues, setup: snap.setup, jobs: snap.jobs
                )
            }
        }
        return FfiLaneActionResult(ok: true, name: name, action: "kill")
    }

    public func setRepoPaused(repo: String, paused: Bool, actor: String?) async throws -> FfiRepoStatus {
        mutateAndNotify {
            guard let status = state.snapshot.status else {
                return FfiRepoStatus(
                    name: repo, provider: "anvil", slug: repo, integration: "staging", paused: paused,
                    autoRecovery: true, recoveryActive: false, inFlight: 0, effectiveCap: 2,
                    configuredCap: 2, queued: 0, openAsks: 0, webUrl: "", maxRounds: 5, heavy: false
                )
            }
            var updatedRepo: FfiRepoStatus?
            let nextRepos = status.repos.map { r -> FfiRepoStatus in
                guard r.name == repo else { return r }
                let next = FfiRepoStatus(
                    name: r.name, provider: r.provider, slug: r.slug, integration: r.integration,
                    paused: paused, autoRecovery: r.autoRecovery, recoveryActive: r.recoveryActive,
                    inFlight: r.inFlight, effectiveCap: r.effectiveCap, configuredCap: r.configuredCap,
                    queued: r.queued, openAsks: r.openAsks, webUrl: r.webUrl,
                    maxRounds: r.maxRounds, heavy: r.heavy
                )
                updatedRepo = next
                return next
            }
            let nextStatus = FfiStatusSnapshot(
                now: status.now, heavy: status.heavy, heavyInFlight: status.heavyInFlight,
                heavyCap: status.heavyCap, repos: nextRepos, activeLanes: status.activeLanes,
                openAsks: status.openAsks, recentEvents: status.recentEvents,
                recentDone: status.recentDone, accounts: status.accounts
            )
            mutateSnapshot { snap in
                FfiBoardSnapshot(
                    fetchedAt: snap.fetchedAt, status: nextStatus, stats: snap.stats,
                    queue: snap.queue, recentDone: snap.recentDone, doneHours: snap.doneHours,
                    lanes: snap.lanes, asks: snap.asks, events: snap.events, issues: snap.issues, setup: snap.setup, jobs: snap.jobs
                )
            }
            return updatedRepo ?? nextRepos[0]
        }
    }

    public func drive(repo: String?) async throws -> [FfiDriveReport] {
        [FfiDriveReport(repo: repo ?? "drover-ui", actions: ["checked queue"], recoveryActive: false, effectiveCap: 2, inFlight: 1)]
    }

    public func createIssue(
        repo: String, title: String, body: String, labels: [String], enqueue: Bool, actor: String?
    ) async throws -> FfiHostIssue {
        let num = mutateAndNotify {
            let n = nextIssueNum
            nextIssueNum += 1
            let fleet = FfiFleetIssue(
                repo: repo, paused: false, number: n, title: title, body: body, state: "open",
                labels: labels, url: "https://anvil.local/\(repo)/issues/\(n)",
                queued: enqueue, stage: enqueue ? .queued : nil, round: 0, prNumber: nil,
                lane: nil, blockedBy: [], waiting: nil
            )
            var nextQueue = state.snapshot.queue
            if enqueue {
                nextQueue.append(
                    FfiQueueEntry(
                        repo: repo, issue: n, position: Int64(nextQueue.count), stage: .queued, round: 0,
                        blockedBy: [], lane: nil, prNumber: nil, prUrl: nil, issueUrl: fleet.url,
                        title: title, headSha: nil, failedHeads: [], lastVerdict: nil, waiting: nil,
                        updatedAt: 1_797_753_500, isSpike: false
                    )
                )
            }
            mutateSnapshot { snap in
                FfiBoardSnapshot(
                    fetchedAt: snap.fetchedAt, status: snap.status, stats: snap.stats,
                    queue: nextQueue, recentDone: snap.recentDone, doneHours: snap.doneHours,
                    lanes: snap.lanes, asks: snap.asks, events: snap.events,
                    issues: [fleet] + snap.issues, setup: snap.setup, jobs: snap.jobs
                )
            }
            return n
        }
        return FfiHostIssue(
            number: num, title: title, body: body, state: "open", labels: labels,
            url: "https://anvil.local/\(repo)/issues/\(num)", createdAt: 1_797_753_500
        )
    }

    public func runOp(_ op: FleetOpKind, repo: String?, force: Bool?) async throws -> String {
        switch op {
        case .housekeep: #"{"ok":true,"pruned":3,"reclaimed_mb":420}"#
        case .mirrorSync: #"{"ok":true,"synced":2}"#
        case .mirrorWatch: #"{"ok":true,"checked":3,"drift":0}"#
        case .jobsRun: #"{"ok":true,"ran":2,"skipped":1}"#
        }
    }

    public func runJob(repo: String, job: String, force: Bool) async throws -> String {
        mutateAndNotify {
            let nextJobs = state.snapshot.jobs?.map { item -> FfiJobRecord in
                guard item.repo == repo && item.job == job else { return item }
                return FfiJobRecord(
                    repo: item.repo,
                    job: item.job,
                    kind: item.kind,
                    builtin: item.builtin,
                    ratchet: item.ratchet,
                    enabled: item.enabled,
                    repoPaused: item.repoPaused,
                    intervalSecs: item.intervalSecs,
                    lastRunAt: FixtureData.now,
                    nextRunAt: item.intervalSecs.map { FixtureData.now + Int64($0) },
                    due: false,
                    status: "ok",
                    activeLane: item.activeLane,
                    skipReason: nil,
                    lastSummary: "Manual run triggered (\(force ? "force" : "scheduled"))",
                    lastTail: item.lastTail,
                    openIssue: item.openIssue,
                    metrics: item.metrics
                )
            }
            mutateSnapshot { snap in
                FfiBoardSnapshot(
                    fetchedAt: snap.fetchedAt, status: snap.status, stats: snap.stats,
                    queue: snap.queue, recentDone: snap.recentDone, doneHours: snap.doneHours,
                    lanes: snap.lanes, asks: snap.asks, events: snap.events, issues: snap.issues,
                    setup: snap.setup, jobs: nextJobs
                )
            }
        }
        return #"{"ok":true,"started":true}"#
    }

    private func mutateAndNotify<T>(_ body: () -> T) -> T {
        let (result, activeListener, updatedState): (T, BoardListener?, FfiBoardState) = lock.withLock {
            let value = body()
            return (value, listener, state)
        }
        activeListener?.onState(state: updatedState)
        return result
    }

    private func mutateSnapshot(_ transform: (FfiBoardSnapshot) -> FfiBoardSnapshot) {
        let updated = transform(state.snapshot)
        state = FfiBoardState(
            revision: state.revision &+ 1,
            connection: state.connection,
            snapshot: updated,
            stale: state.stale,
            refreshNeeded: state.refreshNeeded,
            lastError: state.lastError,
            sseReconnects: state.sseReconnects,
            lastEventId: state.lastEventId
        )
    }
}

/// Deterministic fixture payloads matching Drover's real REST contract.
public enum FixtureData {
    public static let now: Int64 = 1_797_753_600

    public static let initialState = FfiBoardState(
        revision: 0,
        connection: .live,
        snapshot: FfiBoardSnapshot(
            fetchedAt: now,
            status: FfiStatusSnapshot(
                now: now,
                heavy: FfiHeavySlots(
                    active: 1,
                    max: 2,
                    holders: [
                        FfiHeavyHolder(repo: "drover-ui", issue: 51, lane: "drover-ui-51-impl", role: "impl")
                    ]
                ),
                heavyInFlight: 1,
                heavyCap: 2,
                repos: [
                    FfiRepoStatus(
                        name: "drover-ui", provider: "anvil", slug: "jirathip/drover-ui", integration: "staging",
                        paused: false, autoRecovery: true, recoveryActive: false, inFlight: 2,
                        effectiveCap: 3, configuredCap: 3, queued: 3, openAsks: 1,
                        webUrl: "https://anvil.local/drover-ui", maxRounds: 5, heavy: true
                    ),
                    FfiRepoStatus(
                        name: "drover", provider: "anvil", slug: "jirathip/drover", integration: "staging",
                        paused: false, autoRecovery: true, recoveryActive: false, inFlight: 1,
                        effectiveCap: 2, configuredCap: 2, queued: 1, openAsks: 0,
                        webUrl: "https://anvil.local/drover", maxRounds: 5, heavy: true
                    ),
                    FfiRepoStatus(
                        name: "anvil", provider: "anvil", slug: "jirathip/anvil", integration: "staging",
                        paused: true, autoRecovery: true, recoveryActive: false, inFlight: 0,
                        effectiveCap: 0, configuredCap: 2, queued: 0, openAsks: 0,
                        webUrl: "https://anvil.local/anvil", maxRounds: 4, heavy: false
                    ),
                ],
                activeLanes: sampleLanes.filter(\.isLive),
                openAsks: sampleAsks,
                recentEvents: sampleEvents,
                recentDone: sampleRecentDone,
                accounts: sampleAccounts
            ),
            stats: FfiDashboardStats(
                merged7d: 18,
                mergedDaily: [1, 3, 2, 4, 2, 3, 3],
                doneToday: 3,
                busy: 2,
                approval: 1,
                owner: 1,
                rateLimited: 0,
                roundsPerIssue: 1.4,
                inFlight: 2,
                inFlightCap: 5,
                needsYou: 1,
                inProgress: 2,
                queued: 4
            ),
            queue: sampleQueue,
            recentDone: sampleRecentDone,
            doneHours: 24,
            lanes: sampleLanes,
            asks: sampleAsks,
            events: sampleEvents,
            issues: sampleIssues,
            setup: sampleSetup,
            jobs: sampleJobs
        ),
        stale: false,
        refreshNeeded: false,
        lastError: nil,
        sseReconnects: 0,
        lastEventId: "ev-42"
    )

    public static let sampleQueue: [FfiQueueEntry] = [
        FfiQueueEntry(
            repo: "drover-ui", issue: 51, position: 0, stage: .impl, round: 1, blockedBy: [],
            lane: "drover-ui-51-impl", prNumber: 67, prUrl: "https://anvil.local/drover-ui/pulls/67",
            issueUrl: "https://anvil.local/drover-ui/issues/51",
            title: "native(wave 3): add thin SwiftUI iOS/iPad app over drover-ffi",
            headSha: "a4b81f290cde", failedHeads: [], lastVerdict: "PASS",
            waiting: nil, updatedAt: now - 45, isSpike: false
        ),
        FfiQueueEntry(
            repo: "drover-ui", issue: 50, position: 1, stage: .review, round: 2, blockedBy: [],
            lane: "drover-ui-50-review", prNumber: 68, prUrl: "https://anvil.local/drover-ui/pulls/68",
            issueUrl: "https://anvil.local/drover-ui/issues/50",
            title: "native(wave 2): add crates/drover-desktop GPUI macOS app",
            headSha: "c93e1a7012ff", failedHeads: [], lastVerdict: "CHANGES_REQUESTED",
            waiting: nil, updatedAt: now - 310, isSpike: false
        ),
        FfiQueueEntry(
            repo: "drover-ui", issue: 65, position: 2, stage: .queued, round: 0, blockedBy: [51],
            lane: nil, prNumber: nil, prUrl: nil,
            issueUrl: "https://anvil.local/drover-ui/issues/65",
            title: "ios: add live activities widget for active lane telemetry",
            headSha: nil, failedHeads: [], lastVerdict: nil,
            waiting: "blocked by #51", updatedAt: now - 1_200, isSpike: false
        ),
        FfiQueueEntry(
            repo: "drover", issue: 102, position: 0, stage: .parked, round: 1, blockedBy: [],
            lane: nil, prNumber: nil, prUrl: nil,
            issueUrl: "https://anvil.local/drover/issues/102",
            title: "serve: add APNs push delivery alongside Web Push",
            headSha: nil, failedHeads: [], lastVerdict: nil,
            waiting: "parked by owner", updatedAt: now - 3_800, isSpike: false
        ),
    ]

    public static let sampleRecentDone: [FfiRecentDone] = [
        FfiRecentDone(
            repo: "drover-ui", issue: 49,
            title: "native(wave 1): add crates/drover-client and crates/drover-ffi (UniFFI 0.33)",
            prNumber: 66, mergeSha: "915c9e79f9a3", mergedAt: now - 1_800
        ),
        FfiRecentDone(
            repo: "drover-ui", issue: 64,
            title: "ui: render both 5h and 7d quota bars with reset timers per account",
            prNumber: 64, mergeSha: "360e1c1a90ab", mergedAt: now - 14_400
        ),
        FfiRecentDone(
            repo: "drover", issue: 101,
            title: "ratchet: expose GET /api/v1/setup readiness gap snapshot",
            prNumber: 104, mergeSha: "1c9bb0c4ef21", mergedAt: now - 28_800
        ),
    ]

    public static let sampleLanes: [FfiLaneInfo] = [
        FfiLaneInfo(
            name: "drover-ui-51-impl", repo: "drover-ui", issue: 51, role: "impl", state: "running",
            cwd: "/work/drover-ui/issue-51", exit: nil, acp: "claude", account: "claude-pro-1",
            model: "claude-opus-4-6", effort: "high", since: now - 840, tokS: 74,
            rssBytes: 642_000_000, cpuPct: 48, branch: "drover/issue-51", prNumber: 67, isLive: true
        ),
        FfiLaneInfo(
            name: "drover-ui-50-review", repo: "drover-ui", issue: 50, role: "review", state: "running",
            cwd: "/work/drover-ui/issue-50", exit: nil, acp: "codex", account: "openai-team-2",
            model: "gpt-5.4-codex", effort: "medium", since: now - 210, tokS: 118,
            rssBytes: 318_000_000, cpuPct: 22, branch: "drover/issue-50", prNumber: 68, isLive: true
        ),
        FfiLaneInfo(
            name: "drover-ui-49-verify", repo: "drover-ui", issue: 49, role: "verify", state: "exited",
            cwd: "/work/drover-ui/issue-49", exit: 0, acp: "claude", account: "claude-pro-1",
            model: "claude-sonnet-4-6", effort: "low", since: now - 2_400, tokS: nil,
            rssBytes: nil, cpuPct: nil, branch: "drover/issue-49", prNumber: 66, isLive: false
        ),
    ]

    public static let sampleAsks: [FfiAskRecord] = [
        FfiAskRecord(
            id: "ask-51-design",
            repo: "drover-ui",
            issue: 51,
            kind: "design",
            question: """
            Approve the Liquid Glass adaptive navigation for iPhone and iPad?
            1. Keep 4 tabs on iPhone (Queue, Events, Lanes, Ops) with pinned Needs-You Ask cards above.
            2. Use NavigationSplitView sidebar on iPad with quick repo filters and Limits sheet.
            ---
            Spec: Consumes `DroverFFI` (UniFFI 0.33) with zero duplicated HTTP/SSE or reducer logic in Swift.
            """,
            options: ["Approve", "Simplify to 3 tabs", "Pause lane"],
            status: "open",
            answer: nil,
            answeredBy: nil,
            createdAt: now - 180,
            answeredAt: nil,
            images: ["preview-ios.png"]
        )
    ]

    public static let sampleEvents: [FfiEventRecord] = [
        FfiEventRecord(
            seq: 42, ts: now - 90, repo: "drover-ui", issue: 51, kind: "checks", actor: "gatekeeper",
            dataJson: #"{"summary":"All Rust and Swift checks green","verdict":"PASS","pr":67,"sha":"a4b81f290cde","lane":"drover-ui-51-impl","gates":{"rust/clippy":"pass","rust/test":"pass","local/ui-checks":"pass"}}"#
        ),
        FfiEventRecord(
            seq: 41, ts: now - 300, repo: "drover-ui", issue: 50, kind: "review", actor: "codex-reviewer",
            dataJson: #"{"summary":"Split toolbar actions into compact view","verdict":"CHANGES_REQUESTED","pr":68,"sha":"c93e1a7012ff","lane":"drover-ui-50-review","round":2}"#
        ),
        FfiEventRecord(
            seq: 40, ts: now - 1_800, repo: "drover-ui", issue: 49, kind: "merged", actor: "drover",
            dataJson: #"{"summary":"Merged PR #66 into staging","pr":66,"merge_sha":"915c9e79f9a3","branch":"drover/issue-49"}"#
        ),
    ]

    public static let olderEvents: [FfiEventRecord] = [
        FfiEventRecord(
            seq: 39, ts: now - 4_200, repo: "drover", issue: 101, kind: "ask-answered", actor: "owner",
            dataJson: #"{"question":"Expose /api/v1/setup on default router?","answer":"Yes, ship it"}"#
        ),
        FfiEventRecord(
            seq: 38, ts: now - 7_200, repo: "drover-ui", issue: 64, kind: "merged", actor: "drover",
            dataJson: #"{"summary":"Merged PR #64 into staging","pr":64,"merge_sha":"360e1c1a90ab"}"#
        ),
    ]

    public static let sampleAccounts: [FfiAccountSummary] = [
        FfiAccountSummary(
            provider: "claude",
            active: "claude-pro-1",
            rotation: ["claude-pro-1", "claude-pro-2"],
            accounts: [
                FfiAccountInfo(
                    name: "claude-pro-1", state: "active", limitedUntil: nil,
                    maxUsedPct: 38, leftPct: 62,
                    windows: [
                        FfiUsageWindow(label: "5h", usedPct: 38, resetsAt: UInt64(now + 7_920)),
                        FfiUsageWindow(label: "7d", usedPct: 24, resetsAt: UInt64(now + 388_800)),
                    ],
                    ending: false, runs: 14
                ),
                FfiAccountInfo(
                    name: "claude-pro-2", state: "ready", limitedUntil: nil,
                    maxUsedPct: 12, leftPct: 88,
                    windows: [
                        FfiUsageWindow(label: "5h", usedPct: 12, resetsAt: UInt64(now + 14_400)),
                        FfiUsageWindow(label: "7d", usedPct: 10, resetsAt: UInt64(now + 432_000)),
                    ],
                    ending: false, runs: 4
                ),
            ]
        ),
        FfiAccountSummary(
            provider: "codex",
            active: "openai-team-2",
            rotation: ["openai-team-2", "openai-team-1"],
            accounts: [
                FfiAccountInfo(
                    name: "openai-team-2", state: "active", limitedUntil: nil,
                    maxUsedPct: 78, leftPct: 22,
                    windows: [
                        FfiUsageWindow(label: "5h", usedPct: 78, resetsAt: UInt64(now + 3_240)),
                        FfiUsageWindow(label: "7d", usedPct: 51, resetsAt: UInt64(now + 216_000)),
                    ],
                    ending: true, runs: 21
                ),
                FfiAccountInfo(
                    name: "openai-team-1", state: "limited", limitedUntil: UInt64(now + 1_800),
                    maxUsedPct: 97, leftPct: 3,
                    windows: [
                        FfiUsageWindow(label: "5h", usedPct: 97, resetsAt: UInt64(now + 1_800)),
                        FfiUsageWindow(label: "7d", usedPct: 89, resetsAt: UInt64(now + 129_600)),
                    ],
                    ending: false, runs: 32
                ),
            ]
        ),
    ]

    public static let sampleIssues: [FfiFleetIssue] = [
        FfiFleetIssue(
            repo: "drover-ui", paused: false, number: 69,
            title: "ios: add home-screen widget showing open asks and active lanes",
            body: "WidgetKit extension reading shared App Group snapshot cache.", state: "open",
            labels: ["native", "apple"], url: "https://anvil.local/drover-ui/issues/69",
            queued: false, stage: nil, round: 0, prNumber: nil, lane: nil, blockedBy: [], waiting: nil
        ),
        FfiFleetIssue(
            repo: "drover", paused: false, number: 105,
            title: "push: add native APNs sender for iOS TestFlight builds",
            body: "Send APNs alerts when owner asks open or accounts hit rate limits.", state: "open",
            labels: ["push", "apple"], url: "https://anvil.local/drover/issues/105",
            queued: false, stage: nil, round: 0, prNumber: nil, lane: nil, blockedBy: [], waiting: nil
        ),
    ]

    public static let sampleSetup = FfiSetupSnapshot(repos: [
        FfiRepoSetup(repo: "drover-ui", scannedAt: now - 3_600, gaps: [
            FfiSetupGap(
                id: "asc-secret", gap: "TestFlight ASC_KEY_P8 secret not configured on GitHub mirror",
                fix: "gh secret set ASC_KEY_P8 < AuthKey.p8", scope: "repo", required: false, feature: "testflight"
            )
        ]),
        FfiRepoSetup(repo: "drover", scannedAt: now - 3_600, gaps: []),
    ])

    public static let sampleJobs: [FfiJobRecord] = [
        FfiJobRecord(
            repo: "drover-ui",
            job: "speed-app",
            kind: "ratchet",
            builtin: false,
            ratchet: true,
            enabled: true,
            repoPaused: false,
            intervalSecs: 604_800,
            lastRunAt: now - 4 * 3_600,
            nextRunAt: now + 6 * 86_400,
            due: false,
            status: "ok",
            activeLane: nil,
            skipReason: nil,
            lastSummary: "Bundle and status latency measured on staging",
            lastTail: "status-ms=14ms (prev 22ms)\nbundle-kb=58KB (prev 49KB, slipped)\n",
            openIssue: FfiJobOpenIssue(number: 51, title: "native(wave 3): add thin SwiftUI iOS/iPad app", url: "https://anvil.local/drover-ui/issues/51"),
            metrics: [
                FfiJobMetric(
                    name: "status-ms", value: 14, prevValue: 22, unit: "ms",
                    better: "lower", slipped: false, history: [25, 22, 14]
                ),
                FfiJobMetric(
                    name: "bundle-kb", value: 58, prevValue: 49, unit: "KB",
                    better: "lower", slipped: true, history: [46, 49, 58]
                ),
            ]
        ),
        FfiJobRecord(
            repo: "drover-ui",
            job: "nightly",
            kind: "builtin",
            builtin: true,
            ratchet: false,
            enabled: true,
            repoPaused: false,
            intervalSecs: 86_400,
            lastRunAt: now - 4 * 3_600,
            nextRunAt: now + 20 * 3_600,
            due: false,
            status: "ok",
            activeLane: nil,
            skipReason: nil,
            lastSummary: "All nightly UI invariant checks passed",
            lastTail: "199/199 web tests passed\n15 schemes + 4 packs verified\n",
            openIssue: nil,
            metrics: []
        ),
        FfiJobRecord(
            repo: "drover",
            job: "invariants",
            kind: "ratchet",
            builtin: false,
            ratchet: true,
            enabled: true,
            repoPaused: false,
            intervalSecs: 604_800,
            lastRunAt: now - 8 * 86_400,
            nextRunAt: now - 3_600,
            due: true,
            status: "skipped",
            activeLane: nil,
            skipReason: "no recipe",
            lastSummary: nil,
            lastTail: nil,
            openIssue: nil,
            metrics: []
        ),
        FfiJobRecord(
            repo: "anvil",
            job: "nightly",
            kind: "builtin",
            builtin: true,
            ratchet: false,
            enabled: true,
            repoPaused: true,
            intervalSecs: 86_400,
            lastRunAt: now - 10 * 86_400,
            nextRunAt: now,
            due: true,
            status: "error",
            activeLane: nil,
            skipReason: nil,
            lastSummary: "exit code 1",
            lastTail: nil,
            openIssue: nil,
            metrics: []
        ),
    ]

    public static let samplePrs: [FfiHostPr] = [
        FfiHostPr(
            number: 67, issue: 51, title: "native(wave 3): add thin SwiftUI iOS/iPad app",
            body: "Thin `@Observable` Liquid Glass app over `crates/drover-ffi`.", state: "open",
            headBranch: "drover/issue-51", headSha: "a4b81f290cde", baseBranch: "staging",
            mergeable: true, draft: false, url: "https://anvil.local/drover-ui/pulls/67"
        )
    ]

    public static let samplePrDiff = """
    diff --git a/apple/Package.swift b/apple/Package.swift
    new file mode 100644
    index 0000000..8f2a9c1
    --- /dev/null
    +++ b/apple/Package.swift
    @@ -0,0 +1,12 @@
    +// swift-tools-version: 6.2
    +import PackageDescription
    +
    +let package = Package(
    +    name: "Drover",
    +    platforms: [.iOS(.v26), .macOS(.v26)],
    +    products: [.library(name: "DroverUI", targets: ["DroverUI"])],
    +    dependencies: [.package(path: "DroverFFI")]
    +)
    """

    public static func sampleLaneTail(for name: String) -> String {
        """
        [14:40:02] lane \(name) started on staging
        > bash scripts/build-apple-ffi.sh --platforms macos,ios-sim
        ==> drover-ffi for aarch64-apple-ios-sim (debug)
        ==> Swift 6 bindings generated (UniFFI 0.33.0)
        ==> DroverFFIRust.xcframework ready
        > swift test --package-path apple/DroverFFI
        PASS DroverFFITests (5 tests in 0.42s)
        > swift test --package-path apple
        PASS DroverUITests (14 tests in 0.61s)
        [14:42:18] gatekeeper: rust/clippy PASS · rust/test PASS · local/ui-checks PASS
        """
    }

    /// Valid 1x1 teal PNG for offline ask image preview tests.
    public static let samplePngData = Data(
        base64Encoded: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="
    ) ?? Data()
}
