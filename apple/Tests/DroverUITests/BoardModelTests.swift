// Unit tests for `BoardModel` covering launch modes, queue mutations, asks, events pagination, lanes, ops, and prefs.
import AppKit
import Darwin
import DroverFFI
@testable import DroverUI
import Foundation
import Security
import SwiftUI
import Testing

final class MemoryCredentials: CredentialStore, @unchecked Sendable {
    private let lock = NSLock()
    private var stored: StoredServer?
    private var saveError: Error?
    private var clearError: Error?
    private var saveCalls: Int = 0
    private var clearCalls: Int = 0

    init(initial: StoredServer? = nil, saveError: Error? = nil, clearError: Error? = nil) {
        self.stored = initial
        self.saveError = saveError
        self.clearError = clearError
    }

    var saveCount: Int { lock.withLock { saveCalls } }
    var clearCount: Int { lock.withLock { clearCalls } }

    func setSaveError(_ error: Error?) { lock.withLock { saveError = error } }
    func setClearError(_ error: Error?) { lock.withLock { clearError = error } }

    func load() -> StoredServer? { lock.withLock { stored } }

    func save(_ server: StoredServer) throws {
        try lock.withLock {
            saveCalls += 1
            if let saveError { throw saveError }
            stored = server
        }
    }

    func clear() throws {
        try lock.withLock {
            clearCalls += 1
            if let clearError { throw clearError }
            stored = nil
        }
    }
}

final class MemoryPreferences: PreferencesStore, @unchecked Sendable {
    private let lock = NSLock()
    private var prefs: UserPreferences

    init(initial: UserPreferences = UserPreferences()) {
        self.prefs = initial
    }

    func load() -> UserPreferences { lock.withLock { prefs } }
    func save(_ next: UserPreferences) { lock.withLock { prefs = next } }
}

@MainActor
private func makeModel(
    service: (any BoardService)? = FixtureBoardService(),
    creds: MemoryCredentials = MemoryCredentials(),
    prefs: MemoryPreferences = MemoryPreferences()
) -> BoardModel {
    BoardModel(
        service: service,
        isDemoMode: service is FixtureBoardService,
        credentials: creds,
        preferencesStore: prefs
    )
}

@Test @MainActor func launchWithFixturesFlagHydratesDemoBoardAndHonoursOverrides() async {
    let creds = MemoryCredentials()
    let prefs = MemoryPreferences()
    let model = BoardModel.launch(
        arguments: ["Drover", "-fixtures", "-tab", "lanes", "-look", "terminal", "-scheme", "nord", "-limits"],
        environment: [:],
        credentials: creds,
        preferencesStore: prefs
    )
    #expect(model.isDemoMode)
    #expect(model.selectedTab == .lanes)
    #expect(!model.preferences.followSystem)
    #expect(model.preferences.scheme == .cleanDark)
    #expect(model.showLimits)
    #expect(model.snapshot.queue.count == 4)
    #expect(model.allOpenAsksCount == 1)
}

@Test @MainActor func jobShortcutsOpenTheSheetOverQueue() {
    for tab in ["jobs", "ops"] {
        let model = BoardModel.launch(
            arguments: ["Drover", "-fixtures", "-tab", tab],
            environment: [:],
            credentials: MemoryCredentials(),
            preferencesStore: MemoryPreferences()
        )
        #expect(model.selectedTab == .queue)
        #expect(model.showJobs)
        #expect(BoardTab.allCases == [.fleet, .queue, .events, .lanes])
    }
}

@Test @MainActor func launchWithoutServerOpensServerSetupSheet() {
    let model = BoardModel.launch(
        arguments: ["Drover"],
        environment: [:],
        credentials: MemoryCredentials(),
        preferencesStore: MemoryPreferences()
    )
    #expect(model.service == nil)
    #expect(model.showServerSetup)
}

@Test @MainActor func answerAskClearsOpenAskAndUpdatesToast() async throws {
    let model = makeModel()
    let ask = try #require(model.openAsks.first)
    await model.answerAsk(ask, choice: "Approve")
    #expect(model.openAsks.isEmpty)
    #expect(model.toast?.text.contains("Approve") == true)
}

@Test @MainActor func failedAnswerAndFleetActionShowInsideTheOpenSheet() async throws {
    let service = ControlledBoardService()
    let model = makeModel(service: service)
    let ask = try #require(model.openAsks.first)
    func sheetHeight() -> CGFloat {
        let sheet = Color.clear.frame(width: 390, height: 400).modifier(SheetNotice(model: model))
        return NSHostingView(rootView: sheet).fittingSize.height
    }
    model.dismissToast()
    #expect(sheetHeight() == 400)

    model.showRequests = true
    service.setAnswerError(.Network(message: "server unreachable", offline: true))
    await model.answerAsk(ask, choice: "Approve")
    #expect(model.showRequests)
    #expect(model.openAsks.contains { $0.id == ask.id })
    #expect(!model.busyIDs.contains("ask:\(ask.id)"))
    #expect(model.toast?.tone == .bad)
    #expect(sheetHeight() > 420)

    model.dismissToast()
    #expect(sheetHeight() == 400)
    model.showRequests = false
    model.showJobs = true
    service.setMutationOverrides(runOp: #"{"ok":false,"error":"locked"}"#)
    await model.runOp(.housekeep)
    #expect(model.showJobs)
    #expect(model.toast?.tone == .bad)
    #expect(sheetHeight() > 420)
}

@Test @MainActor func queueMutationsReorderParkSetBlockersRemoveAndEnqueue() async throws {
    let model = makeModel()
    let second = try #require(model.snapshot.queue.first(where: { $0.repo == "drover-ui" && $0.issue == 50 }))
    await model.moveToTop(second)
    let firstAfter = try #require(model.snapshot.queue.first(where: { $0.repo == "drover-ui" }))
    #expect(firstAfter.issue == 50)

    await model.togglePark(firstAfter)
    let parked = try #require(model.snapshot.queue.first(where: { $0.repo == "drover-ui" && $0.issue == 50 }))
    #expect(parked.stage == .parked)

    await model.setBlockers(parked, blockers: [51])
    let blocked = try #require(model.snapshot.queue.first(where: { $0.repo == "drover-ui" && $0.issue == 50 }))
    #expect(blocked.blockedBy == [51])

    await model.removeFromQueue(blocked)
    #expect(!model.snapshot.queue.contains(where: { $0.repo == "drover-ui" && $0.issue == 50 }))

    let backlogFirst = try #require(model.backlogIssues.first)
    await model.enqueueIssue(repo: backlogFirst.repo, issue: backlogFirst.number, spike: true, timeboxSecs: 900)
    #expect(model.snapshot.queue.contains(where: { $0.repo == backlogFirst.repo && $0.issue == backlogFirst.number && $0.isSpike }))
}

@Test @MainActor func createIssueAndToggleRepoPauseAndDoneWindow() async throws {
    let model = makeModel()
    let ok = await model.createIssue(
        repo: "drover-ui",
        title: "Add Siri shortcut for Drive",
        body: "Trigger drive from Shortcuts app",
        labels: ["ios"],
        enqueue: true
    )
    #expect(ok)
    #expect(model.snapshot.queue.contains(where: { $0.title == "Add Siri shortcut for Drive" }))

    let repo = try #require(model.repoStatus(named: "drover-ui"))
    #expect(!repo.paused)
    await model.toggleRepoPause(repo)
    #expect(model.repoStatus(named: "drover-ui")?.paused == true)

    await model.setDoneWindow(.week)
    #expect(model.preferences.doneWindow == .week)
    #expect(model.snapshot.doneHours == 168)
}

@Test @MainActor func eventsPaginationLanesAndFleetOpsWorkEndToEnd() async throws {
    let model = makeModel()
    let initialCount = model.allEvents.count
    await model.loadOlderEvents()
    #expect(model.allEvents.count > initialCount)

    let lane = try #require(model.filteredLanes.first { $0.isLive })
    let tail = try await model.fetchLaneTail(name: lane.name, lines: 140)
    #expect(tail.tail.contains("PASS"))

    await model.killLane(lane)
    let afterKill = try #require(model.snapshot.lanes.first(where: { $0.name == lane.name }))
    #expect(!afterKill.isLive)

    await model.runOp(.housekeep)
    #expect(model.toast?.text.contains("Housekeep") == true)
    await model.drive(repo: "drover-ui")
    #expect(model.toast?.text.contains("Drive drover-ui") == true)
}

@Test @MainActor func disconnectClearsCredentialsAndOpensSetup() {
    let creds = MemoryCredentials(initial: StoredServer(url: "https://drover.example", token: "tok"))
    let model = makeModel(creds: creds)
    model.disconnect()
    #expect(creds.load() == nil)
    #expect(model.service == nil)
    #expect(model.showServerSetup)
}

@Test @MainActor func loadOlderEventsTracksCursorsPerFilterWithoutSkippingUnseenEvents() async {
    let model = makeModel()
    #expect(model.allEvents.map(\.seq) == [42, 41, 40])

    // Filter to `merged` and load older -> fetches seq 38 (`merged`), skipping seq 39 (`ask-answered`).
    model.selectedEventKind = "merged"
    await model.loadOlderEvents()
    #expect(model.allEvents.map(\.seq) == [42, 41, 40, 38])

    // Clearing the filter and loading older must start from the unfiltered cursor (seq 40),
    // not seq 38, so seq 39 (`ask-answered`) is fetched without a silent gap.
    model.selectedEventKind = nil
    await model.loadOlderEvents()
    #expect(model.allEvents.map(\.seq) == [42, 41, 40, 39, 38])
}

/// Test double that suspends mutations on a barrier so tests can disconnect, switch servers, or test concurrency mid-flight.
final class ControlledBoardService: BoardService, @unchecked Sendable {
    final class FakeSubscription: BoardSubscription, @unchecked Sendable {
        private let lock = NSLock()
        private var cancelled = false

        func cancel() { lock.withLock { cancelled = true } }
        func isCancelled() -> Bool { lock.withLock { cancelled } }
    }

    /// Push calls in the order one server saw them, whichever connection sent them.
    private final class PushLog: @unchecked Sendable {
        private let lock = NSLock()
        private var calls: [String] = []

        var all: [String] { lock.withLock { calls } }
        func append(_ call: String) { lock.withLock { calls.append(call) } }
    }

    let baseURLString: String
    private let inner: FixtureBoardService
    private let lock = NSLock()
    private var holdMutations = false
    private var sheets: [String: Data] = [:]
    private var writtenPets: [String] = []
    private var pets: (@Sendable (String) throws -> FfiShelfPet)?
    private var nextState: FfiBoardState?
    private var enteredContinuation: CheckedContinuation<Void, Never>?
    private var releaseContinuation: CheckedContinuation<Void, Never>?
    private var holdLaneStop = false
    private var stopEnteredContinuation: CheckedContinuation<Void, Never>?
    private var stopReleaseContinuation: CheckedContinuation<Void, Never>?
    private var holdHealth = false
    private var healthEnteredContinuation: CheckedContinuation<Void, Never>?
    private var healthReleaseContinuation: CheckedContinuation<Void, Never>?
    private var listeners: [BoardListener] = []
    private var subscriptions: [FakeSubscription] = []
    private var subscribedDoneHours: [UInt64] = []
    private var queuedRefreshErrors: [FfiError] = []
    private var refreshHandler: (@Sendable (UInt64, UInt32) async throws -> FfiBoardState)?
    private var eventsHandler: (@Sendable (String?, UInt32?, Int64?, [String]) async throws -> [FfiEventRecord])?
    private var refreshCalls = 0
    private var clearCacheCalls = 0
    private var killCalls = 0
    private var createdRepos: [String] = []
    private var eventArchive: [FfiEventRecord]?
    private var recordedBeforeSeqs: [Int64?] = []
    private var queueReorderOverride: Bool?
    private var queueRemoveOverride: Bool?
    private var queueSetBlockersOverride: Bool?
    private var queueSetParkedOverride: FfiQueueParkResult?
    private var laneStopOverride: FfiLaneActionResult?
    private var laneKillOverride: FfiLaneActionResult?
    private var repoPauseOverride: FfiRepoStatus?
    private var runOpOverride: String?
    private var answerError: FfiError?
    private var runJobOverride: Result<String, FfiError>?
    private var jobRuns: [(repo: String, job: String, force: Bool)] = []
    private var healthOverride: FfiHealth?
    private let pushLog: PushLog
    private var pushReply: Result<FfiApnsRegistration, FfiError> = .success(.init(registered: true, enabled: true))
    private var pushGate: (@Sendable () async -> Void)?
    private var fleet: FfiFleetGlance?
    private var sheetReads: [String] = []

    init(
        url: String = "https://server-a.example",
        state: FfiBoardState = FixtureData.initialState,
        eventArchive: [FfiEventRecord]? = nil,
        healthOverride: FfiHealth? = nil,
        sharingPushLogOf other: ControlledBoardService? = nil
    ) {
        self.baseURLString = url
        self.pushLog = other?.pushLog ?? PushLog()
        self.inner = FixtureBoardService(state: state)
        self.eventArchive = eventArchive
        self.healthOverride = healthOverride
    }

    func setRefreshHandler(_ handler: (@Sendable (UInt64, UInt32) async throws -> FfiBoardState)?) {
        lock.withLock { refreshHandler = handler }
    }

    func setEventsHandler(
        _ handler: (@Sendable (String?, UInt32?, Int64?, [String]) async throws -> [FfiEventRecord])?
    ) {
        lock.withLock { eventsHandler = handler }
    }

    func setRunJobOverride(_ result: Result<String, FfiError>?) {
        lock.withLock { runJobOverride = result }
    }

    func setMutationOverrides(
        queueReorder: Bool? = nil,
        queueRemove: Bool? = nil,
        queueSetBlockers: Bool? = nil,
        queueSetParked: FfiQueueParkResult? = nil,
        laneStop: FfiLaneActionResult? = nil,
        laneKill: FfiLaneActionResult? = nil,
        repoPause: FfiRepoStatus? = nil,
        runOp: String? = nil
    ) {
        lock.withLock {
            queueReorderOverride = queueReorder
            queueRemoveOverride = queueRemove
            queueSetBlockersOverride = queueSetBlockers
            queueSetParkedOverride = queueSetParked
            laneStopOverride = laneStop
            laneKillOverride = laneKill
            repoPauseOverride = repoPause
            runOpOverride = runOp
        }
    }

    var pushCalls: [String] { pushLog.all }
    func setPushReply(_ reply: Result<FfiApnsRegistration, FfiError>) { lock.withLock { pushReply = reply } }
    func setPushGate(_ gate: (@Sendable () async -> Void)?) { lock.withLock { pushGate = gate } }
    func setFleet(_ glance: FfiFleetGlance?) { lock.withLock { fleet = glance } }

    private func push(_ call: String) async throws -> FfiApnsRegistration {
        pushLog.append(call)
        let (reply, gate) = lock.withLock { (pushReply, pushGate) }
        await gate?()
        return try reply.get()
    }

    func registerApns(token: Data, env: FfiApnsEnv, deviceId: String) async throws -> FfiApnsRegistration {
        try await push("+alert \(String(decoding: token, as: UTF8.self)) \(env)")
    }

    func registerApnsActivity(
        token: Data, env: FfiApnsEnv, deviceId: String, activity: FfiActivityToken
    ) async throws -> FfiApnsRegistration {
        try await push("+\(Self.name(activity)) \(String(decoding: token, as: UTF8.self))")
    }

    func unregisterApns(deviceId: String) async throws -> Bool {
        try await push("-alert").registered
    }

    func unregisterApnsActivity(deviceId: String, activity: FfiActivityToken?) async throws -> Bool {
        try await push("-\(activity.map(Self.name) ?? "all")").registered
    }

    func publishFleet(path: String?, now: Int64) async throws -> FfiFleetUpdate {
        FfiFleetUpdate(glance: lock.withLock { fleet }, changed: true)
    }

    private static func name(_ activity: FfiActivityToken) -> String {
        switch activity {
        case .start: "start"
        case .update(let id, let pinned): "\(id)\(pinned ? " pinned" : "")"
        }
    }

    func setAnswerError(_ error: FfiError?) {
        lock.withLock { answerError = error }
    }

    func enableMutationBarrier() {
        lock.withLock { holdMutations = true }
    }

    func waitUntilMutationEntered() async {
        await withCheckedContinuation { cont in
            let alreadyWaiting: Bool = lock.withLock {
                if releaseContinuation != nil {
                    return true
                }
                enteredContinuation = cont
                return false
            }
            if alreadyWaiting {
                cont.resume()
            }
        }
    }

    func releaseMutation() {
        let cont: CheckedContinuation<Void, Never>? = lock.withLock {
            holdMutations = false
            let c = releaseContinuation
            releaseContinuation = nil
            return c
        }
        cont?.resume()
    }

    func enableLaneStopBarrier() {
        lock.withLock { holdLaneStop = true }
    }

    func waitUntilLaneStopEntered() async {
        await withCheckedContinuation { cont in
            let alreadyWaiting: Bool = lock.withLock {
                if stopReleaseContinuation != nil {
                    return true
                }
                stopEnteredContinuation = cont
                return false
            }
            if alreadyWaiting {
                cont.resume()
            }
        }
    }

    func releaseLaneStop() {
        let cont: CheckedContinuation<Void, Never>? = lock.withLock {
            holdLaneStop = false
            let c = stopReleaseContinuation
            stopReleaseContinuation = nil
            return c
        }
        cont?.resume()
    }

    func failNextRefreshes(_ errors: [FfiError]) {
        lock.withLock { queuedRefreshErrors.append(contentsOf: errors) }
    }

    func pushSnapshot(_ transform: (FfiBoardSnapshot) -> FfiBoardSnapshot) {
        inner.pushSnapshot(transform)
    }

    private func pauseIfHeld() async {
        let shouldHold = lock.withLock { holdMutations }
        guard shouldHold else { return }
        await withCheckedContinuation { cont in
            let notify: CheckedContinuation<Void, Never>? = lock.withLock {
                releaseContinuation = cont
                let e = enteredContinuation
                enteredContinuation = nil
                return e
            }
            notify?.resume()
        }
    }

    private func pauseLaneStopIfHeld() async {
        let shouldHold = lock.withLock { holdLaneStop }
        guard shouldHold else { return }
        await withCheckedContinuation { cont in
            let notify: CheckedContinuation<Void, Never>? = lock.withLock {
                stopReleaseContinuation = cont
                let e = stopEnteredContinuation
                stopEnteredContinuation = nil
                return e
            }
            notify?.resume()
        }
    }

    func enableHealthBarrier() {
        lock.withLock { holdHealth = true }
    }

    func waitUntilHealthEntered() async {
        await withCheckedContinuation { cont in
            let alreadyWaiting: Bool = lock.withLock {
                if healthReleaseContinuation != nil {
                    return true
                }
                healthEnteredContinuation = cont
                return false
            }
            if alreadyWaiting {
                cont.resume()
            }
        }
    }

    func releaseHealth() {
        let cont: CheckedContinuation<Void, Never>? = lock.withLock {
            holdHealth = false
            let c = healthReleaseContinuation
            healthReleaseContinuation = nil
            return c
        }
        cont?.resume()
    }

    private func pauseHealthIfHeld() async {
        let shouldHold = lock.withLock { holdHealth }
        guard shouldHold else { return }
        await withCheckedContinuation { cont in
            let notify: CheckedContinuation<Void, Never>? = lock.withLock {
                healthReleaseContinuation = cont
                let e = healthEnteredContinuation
                healthEnteredContinuation = nil
                return e
            }
            notify?.resume()
        }
    }

    var subscribeCount: Int { lock.withLock { subscriptions.count } }
    var recordedSubscribeDoneHours: [UInt64] { lock.withLock { subscribedDoneHours } }
    var refreshCount: Int { lock.withLock { refreshCalls } }
    var clearCacheCount: Int { lock.withLock { clearCacheCalls } }
    var laneKillCount: Int { lock.withLock { killCalls } }
    var recordedCreatedRepos: [String] { lock.withLock { createdRepos } }
    var recordedJobRuns: [(repo: String, job: String, force: Bool)] { lock.withLock { jobRuns } }
    var fetchedBeforeSeqs: [Int64?] { lock.withLock { recordedBeforeSeqs } }
    var latestListener: BoardListener? { lock.withLock { listeners.last } }
    var latestSubscription: FakeSubscription? { lock.withLock { subscriptions.last } }

    func currentState() -> FfiBoardState { shownState ?? inner.currentState() }
    func moveToTopOrder(repo: String, issue: UInt64) -> [UInt64] { inner.moveToTopOrder(repo: repo, issue: issue) }
    func clearCache() throws {
        lock.withLock { clearCacheCalls += 1 }
        try inner.clearCache()
    }
    func refresh(doneHours: UInt64, eventsLimit: UInt32) async throws -> FfiBoardState {
        let (injectedError, handler): (FfiError?, (@Sendable (UInt64, UInt32) async throws -> FfiBoardState)?) =
            lock.withLock {
                refreshCalls += 1
                let err = queuedRefreshErrors.isEmpty ? nil : queuedRefreshErrors.removeFirst()
                return (err, refreshHandler)
            }
        if let injectedError {
            throw injectedError
        }
        if let handler {
            return try await handler(doneHours, eventsLimit)
        }
        return try await inner.refresh(doneHours: doneHours, eventsLimit: eventsLimit)
    }

    func subscribe(
        doneHours: UInt64,
        eventsLimit: UInt32,
        listener: BoardListener
    ) throws -> (any BoardSubscription)? {
        let sub = FakeSubscription()
        lock.withLock {
            listeners.append(listener)
            subscriptions.append(sub)
            subscribedDoneHours.append(doneHours)
        }
        return sub
    }

    func health() async throws -> FfiHealth {
        await pauseHealthIfHeld()
        if let override = lock.withLock({ healthOverride }) { return override }
        return try await inner.health()
    }
    func laneTail(name: String, lines: UInt32?) async throws -> FfiLaneTail { try await inner.laneTail(name: name, lines: lines) }
    func askImage(id: String, name: String) async throws -> Data { try await inner.askImage(id: id, name: name) }
    var petSheets: [String: Data] {
        get { lock.withLock { sheets } }
        set { lock.withLock { sheets = newValue } }
    }
    var petReads: [String] { lock.withLock { sheetReads } }
    var shownState: FfiBoardState? {
        get { lock.withLock { nextState } }
        set { lock.withLock { nextState = newValue } }
    }
    var petWrites: [String] { lock.withLock { writtenPets } }
    func setPets(_ answer: @escaping @Sendable (String) throws -> FfiShelfPet) { lock.withLock { pets = answer } }
    private func writePet(_ write: String) throws -> FfiShelfPet {
        let answer = lock.withLock {
            writtenPets.append(write)
            return pets
        }
        guard let answer else { throw FfiError.Http(status: 404, message: "no such call") }
        return try answer(write)
    }
    func choosePet(agent: String, pet: String) async throws { _ = try writePet("choose \(agent) \(pet)") }
    func addPetLink(link: String) async throws -> FfiShelfPet { try writePet("link \(link)") }
    func addPetFile(id: String?, zip: Data) async throws -> FfiShelfPet { try writePet("file \(id ?? "-")") }
    func removePet(id: String) async throws { _ = try writePet("remove \(id)") }
    func petSheet(sheet: String) async throws -> Data {
        lock.withLock { sheetReads.append(sheet) }
        guard let data = petSheets[sheet] else { throw FfiError.Http(status: 404, message: "no such pet") }
        return data
    }
    func events(repo: String?, limit: UInt32?, beforeSeq: Int64?, kinds: [String]) async throws -> [FfiEventRecord] {
        let (handler, archive) = lock.withLock {
            recordedBeforeSeqs.append(beforeSeq)
            return (eventsHandler, eventArchive)
        }
        if let handler {
            return try await handler(repo, limit, beforeSeq, kinds)
        }
        if let archive {
            let filtered = archive
                .filter { ev in
                    if let repo, ev.repo != repo { return false }
                    if let beforeSeq, ev.seq >= beforeSeq { return false }
                    if !kinds.isEmpty && !kinds.contains(ev.kind) { return false }
                    return true
                }
                .sorted { $0.seq > $1.seq }
            let cap = Int(limit ?? 50)
            return Array(filtered.prefix(cap))
        }
        return try await inner.events(repo: repo, limit: limit, beforeSeq: beforeSeq, kinds: kinds)
    }
    func repoPrs(repo: String, open: Bool) async throws -> [FfiHostPr] { try await inner.repoPrs(repo: repo, open: open) }
    func prDiff(repo: String, number: UInt64) async throws -> String { try await inner.prDiff(repo: repo, number: number) }
    func setup(repo: String?) async throws -> FfiSetupSnapshot { try await inner.setup(repo: repo) }

    func answerAsk(id: String, choice: String, actor: String?) async throws -> FfiAskRecord {
        await pauseIfHeld()
        if let error = lock.withLock({ answerError }) { throw error }
        return try await inner.answerAsk(id: id, choice: choice, actor: actor)
    }
    func queueAdd(
        repo: String, issue: UInt64, spike: Bool, spikeTimeboxSecs: UInt64?, actor: String?, fromPr: UInt64?
    ) async throws -> FfiQueueEntry {
        try await inner.queueAdd(repo: repo, issue: issue, spike: spike, spikeTimeboxSecs: spikeTimeboxSecs, actor: actor, fromPr: fromPr)
    }
    func queueRemove(repo: String, issue: UInt64) async throws -> Bool {
        await pauseIfHeld()
        if let override = lock.withLock({ queueRemoveOverride }) { return override }
        return try await inner.queueRemove(repo: repo, issue: issue)
    }
    func queueReorder(repo: String, order: [UInt64], actor: String?) async throws -> Bool {
        await pauseIfHeld()
        if let override = lock.withLock({ queueReorderOverride }) { return override }
        return try await inner.queueReorder(repo: repo, order: order, actor: actor)
    }
    func queueSetBlockers(repo: String, issue: UInt64, blockers: [UInt64], actor: String?) async throws -> Bool {
        if let override = lock.withLock({ queueSetBlockersOverride }) { return override }
        return try await inner.queueSetBlockers(repo: repo, issue: issue, blockers: blockers, actor: actor)
    }
    func queueSetParked(
        repo: String, issue: UInt64, parked: Bool, actor: String?
    ) async throws -> FfiQueueParkResult {
        await pauseIfHeld()
        if let override = lock.withLock({ queueSetParkedOverride }) { return override }
        return try await inner.queueSetParked(repo: repo, issue: issue, parked: parked, actor: actor)
    }
    func laneStop(name: String, actor: String?) async throws -> FfiLaneActionResult {
        await pauseLaneStopIfHeld()
        if let override = lock.withLock({ laneStopOverride }) { return override }
        return try await inner.laneStop(name: name, actor: actor)
    }
    func laneKill(name: String, actor: String?) async throws -> FfiLaneActionResult {
        let override: FfiLaneActionResult? = lock.withLock {
            killCalls += 1
            return laneKillOverride
        }
        if let override { return override }
        return try await inner.laneKill(name: name, actor: actor)
    }
    func setRepoPaused(repo: String, paused: Bool, actor: String?) async throws -> FfiRepoStatus {
        await pauseIfHeld()
        if let override = lock.withLock({ repoPauseOverride }) { return override }
        return try await inner.setRepoPaused(repo: repo, paused: paused, actor: actor)
    }
    func drive(repo: String?) async throws -> [FfiDriveReport] { try await inner.drive(repo: repo) }
    func createIssue(
        repo: String, title: String, body: String, labels: [String], enqueue: Bool, actor: String?
    ) async throws -> FfiHostIssue {
        lock.withLock { createdRepos.append(repo) }
        return try await inner.createIssue(repo: repo, title: title, body: body, labels: labels, enqueue: enqueue, actor: actor)
    }
    func runOp(_ op: FleetOpKind, repo: String?, force: Bool?) async throws -> String {
        if let override = lock.withLock({ runOpOverride }) { return override }
        return try await inner.runOp(op, repo: repo, force: force)
    }
    func runJob(repo: String, job: String, force: Bool) async throws -> String {
        lock.withLock { jobRuns.append((repo: repo, job: job, force: force)) }
        await pauseIfHeld()
        if let override = lock.withLock({ runJobOverride }) {
            return try override.get()
        }
        return try await inner.runJob(repo: repo, job: job, force: force)
    }
}

@Test @MainActor func staleMutationsAfterDisconnectOrServerSwitchDoNotOverwriteBoard() async throws {
    // 1. Tap Park, then disconnect before the server replies: board must stay empty.
    let serverA = ControlledBoardService(url: "https://server-a.example")
    let model = makeModel(service: serverA)
    let entry = try #require(model.snapshot.queue.first)
    serverA.enableMutationBarrier()

    let parkTask = Task { await model.togglePark(entry) }
    await serverA.waitUntilMutationEntered()
    model.disconnect()
    serverA.releaseMutation()
    await parkTask.value

    #expect(model.service == nil)
    #expect(model.boardState == .empty)
    #expect(model.snapshot.queue.isEmpty)
    #expect(model.toast == nil)

    // 2. Start mutations (answerAsk, moveToTop, removeFromQueue, toggleRepoPause), switch to demo mode mid-flight:
    // the stale server's board and toast must not overwrite the newly active server.
    let serverB = ControlledBoardService(url: "https://server-b.example")
    let model2 = makeModel(service: serverB)
    let repo = try #require(model2.repoStatus(named: "drover-ui"))
    serverB.enableMutationBarrier()

    let pauseTask = Task { await model2.toggleRepoPause(repo) }
    await serverB.waitUntilMutationEntered()
    await model2.useDemoFixtures()
    serverB.releaseMutation()
    await pauseTask.value

    #expect(model2.isDemoMode)
    #expect(model2.serverURL == "https://drover.demo.local")
    #expect(model2.repoStatus(named: "drover-ui")?.paused == false)
    #expect(model2.toast?.text.contains("Demo mode") == true)

    // 3. Same protection for answerAsk, moveToTop, and removeFromQueue on disconnect.
    let serverC = ControlledBoardService(url: "https://server-c.example")
    let model3 = makeModel(service: serverC)
    let ask = try #require(model3.openAsks.first)
    serverC.enableMutationBarrier()
    let askTask = Task { await model3.answerAsk(ask, choice: "Approve") }
    await serverC.waitUntilMutationEntered()
    model3.disconnect()
    serverC.releaseMutation()
    await askTask.value
    #expect(model3.boardState == .empty)
    #expect(model3.toast == nil)

    let serverD = ControlledBoardService(url: "https://server-d.example")
    let model4 = makeModel(service: serverD)
    let moveItem = try #require(model4.snapshot.queue.last)
    serverD.enableMutationBarrier()
    let moveTask = Task { await model4.moveToTop(moveItem) }
    await serverD.waitUntilMutationEntered()
    model4.disconnect()
    serverD.releaseMutation()
    await moveTask.value
    #expect(model4.boardState == .empty)
    #expect(model4.toast == nil)

    let serverE = ControlledBoardService(url: "https://server-e.example")
    let model5 = makeModel(service: serverE)
    let rmItem = try #require(model5.snapshot.queue.first)
    serverE.enableMutationBarrier()
    let rmTask = Task { await model5.removeFromQueue(rmItem) }
    await serverE.waitUntilMutationEntered()
    model5.disconnect()
    serverE.releaseMutation()
    await rmTask.value
    #expect(model5.boardState == .empty)
    #expect(model5.toast == nil)
}

@Test @MainActor func liveStreamEndClearsSubscriptionAndAllowsReconnect() async throws {
    let service = ControlledBoardService(url: "https://stream.example")
    let model = makeModel(service: service)

    await model.start()
    #expect(service.subscribeCount == 1)
    let firstListener = try #require(service.latestListener)
    firstListener.onConnection(state: .live)

    // Simulate stream termination with an error.
    firstListener.onEnd(error: FfiError.Local(message: "connection reset"))
    for _ in 0..<40 where model.boardState.connection != .disconnected {
        await Task.yield()
    }
    #expect(model.boardState.connection == .disconnected)
    #expect(model.boardState.stale)
    #expect(model.toast?.text.contains("Stream ended") == true)

    // Calling start() again must open a fresh subscription instead of assuming the dead stream is active.
    await model.start()
    #expect(service.subscribeCount == 2)
    let secondListener = try #require(service.latestListener)
    secondListener.onConnection(state: .live)
    for _ in 0..<40 where model.boardState.connection != .live {
        await Task.yield()
    }
    #expect(model.boardState.connection == .live)

    // After a second stream termination, refresh() must also re-open the live subscription automatically.
    secondListener.onEnd(error: nil)
    for _ in 0..<40 where model.boardState.connection != .disconnected {
        await Task.yield()
    }
    await model.refresh()
    #expect(service.subscribeCount == 3)
}

private func makeEvent(seq: Int64, repo: String = "drover-ui", kind: String = "checks") -> FfiEventRecord {
    FfiEventRecord(
        seq: seq,
        ts: FixtureData.now - (1_100 - seq),
        repo: repo,
        issue: 51,
        kind: kind,
        actor: "drover",
        dataJson: #"{"summary":"Event \#(seq)","round":1}"#
    )
}

private let testStateRevisionCounter = LockedCounter()

private func nextTestStateRevision() -> UInt64 {
    UInt64(testStateRevisionCounter.next()) + 1_000
}

private func makeStateWithEvents(_ events: [FfiEventRecord], revision: UInt64? = nil) -> FfiBoardState {
    let base = FixtureData.initialState.snapshot
    return FfiBoardState(
        revision: revision ?? nextTestStateRevision(),
        connection: .live,
        snapshot: FfiBoardSnapshot(
            fetchedAt: base.fetchedAt,
            status: base.status,
            stats: base.stats,
            queue: base.queue,
            recentDone: base.recentDone,
            doneHours: base.doneHours,
            lanes: base.lanes,
            asks: base.asks,
            events: events,
            issues: base.issues,
            setup: base.setup,
            jobs: base.jobs
        ),
        stale: false,
        refreshNeeded: false,
        lastError: nil,
        sseReconnects: 0,
        lastEventId: events.first.map { "ev-\($0.seq)" }
    )
}

@Test @MainActor func slidingLiveEventWindowRetainsRolledOffEventsAndAvoidsPermanentGaps() async throws {
    let fullArchive = (800...1_150).reversed().map { makeEvent(seq: Int64($0)) }
    let initialWindow = (921...1_000).reversed().map { makeEvent(seq: Int64($0)) }
    let service = ControlledBoardService(
        url: "https://events.example",
        state: makeStateWithEvents(initialWindow),
        eventArchive: fullArchive
    )
    let model = makeModel(service: service)
    model.repoFilter = .all
    await model.start()
    defer { model.stop() }

    // Load older events (871...920) below the initial 80-event live window (921...1000).
    await model.loadOlderEvents()
    #expect(model.allEvents.map(\.seq) == Array((871...1_000).reversed()))

    // 50 new events arrive (1001...1050), sliding the server's 80-event live window to 971...1050.
    // Events 921...970 that rolled off the live window must remain present with no gap.
    let slidWindow = (971...1_050).reversed().map { makeEvent(seq: Int64($0)) }
    let listener = try #require(service.latestListener)
    listener.onState(state: makeStateWithEvents(slidWindow))
    for _ in 0..<40 where model.snapshot.events.first?.seq != 1_050 {
        await Task.yield()
    }
    #expect(model.allEvents.map(\.seq) == Array((871...1_050).reversed()))

    // Loading older again must continue seamlessly from 871 (821...870).
    await model.loadOlderEvents()
    #expect(service.fetchedBeforeSeqs == [921, 871])
    #expect(model.allEvents.map(\.seq) == Array((821...1_050).reversed()))

    // If >80 events jump past our observed range in one snapshot (1071...1150, unseen gap 1051...1070),
    // pre-gap history is reset so `allEvents` has no silent hole and "Load older" walks back from 1071.
    let jumpedWindow = (1_071...1_150).reversed().map { makeEvent(seq: Int64($0)) }
    listener.onState(state: makeStateWithEvents(jumpedWindow))
    for _ in 0..<40 where model.snapshot.events.first?.seq != 1_150 {
        await Task.yield()
    }
    #expect(model.allEvents.map(\.seq) == Array((1_071...1_150).reversed()))

    await model.loadOlderEvents()
    #expect(service.fetchedBeforeSeqs.last == 1_071)
    #expect(model.allEvents.map(\.seq) == Array((1_021...1_150).reversed()))
}

@Test @MainActor func killLaneProceedsWhileGracefulStopIsStillInFlight() async throws {
    let service = ControlledBoardService(url: "https://lanes.example")
    let model = makeModel(service: service)
    let lane = try #require(model.filteredLanes.first { $0.isLive })

    service.enableLaneStopBarrier()
    let stopTask = Task { await model.stopLane(lane) }
    await service.waitUntilLaneStopEntered()
    #expect(model.busyIDs.contains("lane-stop:\(lane.name)"))

    // Kill must NOT be blocked by the in-flight Stop on the same lane.
    await model.killLane(lane)
    #expect(service.laneKillCount == 1)
    #expect(model.toast?.text.contains("Killed \(lane.name)") == true)
    let afterKill = try #require(model.snapshot.lanes.first(where: { $0.name == lane.name }))
    #expect(!afterKill.isLive)

    service.releaseLaneStop()
    await stopTask.value
    #expect(!model.busyIDs.contains("lane-stop:\(lane.name)"))
    #expect(!model.busyIDs.contains("lane-kill:\(lane.name)"))
}

/// Deterministic fake clock for testing reconnect backoff without real wall-clock sleeps.
final class TestReconnectClock: @unchecked Sendable {
    private let lock = NSLock()
    private var delays: [Duration] = []
    private var pendingSleep: CheckedContinuation<Void, any Error>?
    private var scheduledWaiter: CheckedContinuation<Duration, Never>?

    var recordedDelays: [Duration] { lock.withLock { delays } }
    var hasPendingSleep: Bool { lock.withLock { pendingSleep != nil } }

    func sleep(_ duration: Duration) async throws {
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { (cont: CheckedContinuation<Void, any Error>) in
                let (wasCancelled, waiter): (Bool, CheckedContinuation<Duration, Never>?) = lock.withLock {
                    if Task.isCancelled {
                        return (true, nil)
                    }
                    delays.append(duration)
                    pendingSleep = cont
                    let w = scheduledWaiter
                    scheduledWaiter = nil
                    return (false, w)
                }
                if wasCancelled {
                    cont.resume(throwing: CancellationError())
                } else {
                    waiter?.resume(returning: duration)
                }
            }
        } onCancel: {
            let cont: CheckedContinuation<Void, any Error>? = lock.withLock {
                let c = pendingSleep
                pendingSleep = nil
                return c
            }
            cont?.resume(throwing: CancellationError())
        }
    }

    func waitForScheduledDelay() async -> Duration {
        await withCheckedContinuation { cont in
            let existing: Duration? = lock.withLock {
                if pendingSleep != nil, let last = delays.last {
                    return last
                }
                scheduledWaiter = cont
                return nil
            }
            if let existing {
                cont.resume(returning: existing)
            }
        }
    }

    func advance() {
        let cont: CheckedContinuation<Void, any Error>? = lock.withLock {
            let c = pendingSleep
            pendingSleep = nil
            return c
        }
        cont?.resume()
    }
}

@Test @MainActor func endedLiveStreamAutomaticallyReconnectsAfterDaemonRestartAndStopsOnAuthError() async throws {
    let service = ControlledBoardService(url: "https://reconnect.example")
    let clock = TestReconnectClock()
    let model = BoardModel(
        service: service,
        isDemoMode: false,
        credentials: MemoryCredentials(),
        preferencesStore: MemoryPreferences(),
        reconnectBaseDelay: .seconds(2),
        reconnectSleep: { try await clock.sleep($0) }
    )
    await model.start()
    defer { model.stop() }
    #expect(service.subscribeCount == 1)

    // Daemon restarts: first reconnect refresh fails while daemon is down, second succeeds with fresh state.
    service.failNextRefreshes([FfiError.Network(message: "connection refused", offline: false)])
    let postRestartEvent = makeEvent(seq: 999, repo: "drover-ui", kind: "daemon-restarted")
    service.pushSnapshot { snap in
        FfiBoardSnapshot(
            fetchedAt: snap.fetchedAt + 10,
            status: snap.status,
            stats: snap.stats,
            queue: snap.queue,
            recentDone: snap.recentDone,
            doneHours: snap.doneHours,
            lanes: snap.lanes,
            asks: snap.asks,
            events: [postRestartEvent] + snap.events,
            issues: snap.issues,
            setup: snap.setup,
            jobs: snap.jobs
        )
    }

    let firstListener = try #require(service.latestListener)
    firstListener.onEnd(error: FfiError.Network(message: "connection reset", offline: false))

    // First reconnect attempt is scheduled with 2s base delay, fails refresh, then backs off to 4s.
    let firstDelay = await clock.waitForScheduledDelay()
    #expect(firstDelay == .seconds(2))
    clock.advance()

    let secondDelay = await clock.waitForScheduledDelay()
    #expect(secondDelay == .seconds(4))
    clock.advance()

    // Without calling start() or refresh() manually, BoardModel reopens the live stream with fresh state.
    for _ in 0..<80 where service.subscribeCount < 2 {
        await Task.yield()
    }
    #expect(service.subscribeCount == 2)
    #expect(!model.boardState.stale)
    #expect(model.allEvents.contains(where: { $0.seq == 999 }))

    // Once the reopened stream goes live, a subsequent clean stream close (nil error) resets backoff to 2s.
    let secondListener = try #require(service.latestListener)
    secondListener.onConnection(state: .live)
    for _ in 0..<40 where model.boardState.connection != .live {
        await Task.yield()
    }
    secondListener.onEnd(error: nil)
    let thirdDelay = await clock.waitForScheduledDelay()
    #expect(thirdDelay == .seconds(2))
    clock.advance()
    for _ in 0..<80 where service.subscribeCount < 3 {
        await Task.yield()
    }
    #expect(service.subscribeCount == 3)

    // Unauthorized (401) stream termination must NOT schedule another reconnect.
    let thirdListener = try #require(service.latestListener)
    thirdListener.onEnd(error: FfiError.Http(status: 401, message: "unauthorized"))
    for _ in 0..<40 where model.boardState.connection != .disconnected {
        await Task.yield()
    }
    #expect(service.subscribeCount == 3)
    #expect(model.boardState.connection == .disconnected)
    #expect(!clock.hasPendingSleep)
    #expect(clock.recordedDelays == [.seconds(2), .seconds(4), .seconds(2)])
}

@Test @MainActor func demoModeConsumesLiveListenerWithoutAddingUnreadListenersOnRefresh() async {
    let demoService = FixtureBoardService()
    let model = BoardModel(
        service: demoService,
        isDemoMode: true,
        credentials: MemoryCredentials(),
        preferencesStore: MemoryPreferences()
    )

    await model.start()
    defer { model.stop() }
    #expect(demoService.subscribeCount == 1)

    // Repeated refreshes must reuse the active demo subscription instead of registering extra unread listeners.
    await model.refresh()
    await model.refresh()
    #expect(demoService.subscribeCount == 1)

    // Pushing an update in demo mode must arrive live without requiring a manual refresh().
    let liveEvent = makeEvent(seq: 777, repo: "drover-ui", kind: "demo-live")
    demoService.pushSnapshot { snap in
        FfiBoardSnapshot(
            fetchedAt: snap.fetchedAt + 5,
            status: snap.status,
            stats: snap.stats,
            queue: snap.queue,
            recentDone: snap.recentDone,
            doneHours: snap.doneHours,
            lanes: snap.lanes,
            asks: snap.asks,
            events: [liveEvent] + snap.events,
            issues: snap.issues,
            setup: snap.setup,
            jobs: snap.jobs
        )
    }

    for _ in 0..<40 where !model.allEvents.contains(where: { $0.seq == 777 }) {
        await Task.yield()
    }
    #expect(model.allEvents.contains(where: { $0.seq == 777 }))
}

@Test @MainActor func createIssueTrimsRepoAndTitleBeforeSending() async {
    let service = ControlledBoardService(url: "https://create.example")
    let model = makeModel(service: service)

    let ok = await model.createIssue(
        repo: "  drover-ui \n",
        title: "  Trimmed issue title  ",
        body: "details",
        labels: ["ios"],
        enqueue: true
    )
    #expect(ok)
    #expect(service.recordedCreatedRepos == ["drover-ui"])
    #expect(model.snapshot.queue.contains(where: { $0.repo == "drover-ui" && $0.title == "Trimmed issue title" }))
    #expect(model.toast?.text.hasPrefix("Created drover-ui#") == true)

    let blankRepoOK = await model.createIssue(
        repo: "   ",
        title: "Should not send",
        body: "",
        labels: [],
        enqueue: true
    )
    #expect(!blankRepoOK)
    #expect(service.recordedCreatedRepos == ["drover-ui"])
}

@Test @MainActor func negativeMutationResponsesReportErrorsInsteadOfSuccess() async throws {
    let service = ControlledBoardService(url: "https://negative.example")
    let model = makeModel(service: service)
    let entry = try #require(model.snapshot.queue.first(where: { $0.stage != .parked }))
    let lane = try #require(model.filteredLanes.first { $0.isLive })
    let repo = try #require(model.repoStatus(named: "drover-ui"))

    service.setMutationOverrides(
        queueReorder: false,
        queueRemove: false,
        queueSetBlockers: false,
        queueSetParked: FfiQueueParkResult(ok: false, parked: false, changed: false),
        laneStop: FfiLaneActionResult(ok: false, name: lane.name, action: "stop"),
        laneKill: FfiLaneActionResult(ok: false, name: lane.name, action: "kill"),
        repoPause: repo,
        runOp: #"{"ok":false,"error":"locked"}"#
    )

    await model.moveToTop(entry)
    #expect(model.toast?.tone == .bad)
    #expect(model.toast?.text.contains("Could not move") == true)

    await model.togglePark(entry)
    #expect(model.toast?.tone == .bad)
    #expect(model.toast?.text.contains("Could not park") == true)

    model.selectedQueueItem = entry
    await model.removeFromQueue(entry)
    #expect(model.toast?.tone == .bad)
    #expect(model.toast?.text.contains("Could not remove") == true)
    #expect(model.selectedQueueItem?.id == entry.id)

    await model.setBlockers(entry, blockers: [99])
    #expect(model.toast?.tone == .bad)
    #expect(model.toast?.text.contains("Could not update blockers") == true)

    await model.toggleRepoPause(repo)
    #expect(model.toast?.tone == .bad)
    #expect(model.toast?.text.contains("Could not pause") == true)

    await model.stopLane(lane)
    #expect(model.toast?.tone == .bad)
    #expect(model.toast?.text.contains("Could not stop") == true)

    await model.killLane(lane)
    #expect(model.toast?.tone == .bad)
    #expect(model.toast?.text.contains("Could not kill") == true)
    #expect(model.toast?.text.hasPrefix("Killed ") == false)
    #expect(model.snapshot.lanes.first(where: { $0.name == lane.name })?.isLive == true)

    await model.runOp(.housekeep)
    #expect(model.toast?.tone == .bad)
    #expect(model.toast?.text.contains("Housekeep failed") == true)
    #expect(model.toast?.text.contains("error=locked") == true)

    // ok == true with changed == false reports neutral no-op rather than a failure or false state change.
    service.setMutationOverrides(queueSetParked: FfiQueueParkResult(ok: true, parked: true, changed: false))
    await model.togglePark(entry)
    #expect(model.toast?.tone == .neutral)
    #expect(model.toast?.text.contains("already parked") == true)
}

@Test @MainActor func loadOlderEventsRetainsOlderPagesAndAdvancesCursorPastRetentionCap() async throws {
    let olderAnvil = (1...20).reversed().map { makeEvent(seq: Int64($0 * 10), repo: "anvil", kind: "merged") }
    let droverArchive = (301...650).reversed().map { makeEvent(seq: Int64($0), repo: "drover-ui", kind: "checks") }
    let fullArchive = (droverArchive + olderAnvil).sorted { $0.seq > $1.seq }
    let initialWindow = (501...600).reversed().map { makeEvent(seq: Int64($0), repo: "drover-ui", kind: "checks") }

    let service = ControlledBoardService(
        url: "https://cap.example",
        state: makeStateWithEvents(initialWindow),
        eventArchive: fullArchive
    )
    let model = BoardModel(
        service: service,
        isDemoMode: false,
        credentials: MemoryCredentials(),
        preferencesStore: MemoryPreferences(),
        maxRetainedEvents: 100,
        maxPagedEvents: 100
    )
    model.repoFilter = .all
    await model.start()
    defer { model.stop() }
    #expect(model.allEvents.count == 100)

    // Live window is already at maxRetainedEvents (100: seqs 501...600).
    // Paging older must retain 451...500 and advance cursor to 451 instead of discarding and repeating 501.
    await model.loadOlderEvents()
    #expect(service.fetchedBeforeSeqs == [501])
    #expect(model.allEvents.contains(where: { $0.seq == 451 }))
    #expect(model.allEvents.contains(where: { $0.seq == 500 }))

    await model.loadOlderEvents()
    #expect(service.fetchedBeforeSeqs == [501, 451])
    #expect(model.allEvents.contains(where: { $0.seq == 401 }))

    // Exceeding maxPagedEvents (100) keeps the newest-requested older page (351...400) and advances cursor to 351.
    await model.loadOlderEvents()
    #expect(service.fetchedBeforeSeqs == [501, 451, 401])
    #expect(model.allEvents.contains(where: { $0.seq == 351 }))
    #expect(model.allEvents.contains(where: { $0.seq == 400 }))

    await model.loadOlderEvents()
    #expect(service.fetchedBeforeSeqs == [501, 451, 401, 351])
    #expect(model.allEvents.contains(where: { $0.seq == 301 }))

    // With a repo filter returning zero matches in the live window, pagination still fetches older matches
    // and survives subsequent live updates sliding past maxRetainedEvents.
    model.repoFilter = .one("anvil")
    #expect(model.filteredEvents.isEmpty)
    await model.loadOlderEvents()
    #expect(model.filteredEvents.count == 20)
    #expect(model.filteredEvents.last?.seq == 10)

    let slidWindow = (551...650).reversed().map { makeEvent(seq: Int64($0), repo: "drover-ui", kind: "checks") }
    let listener = try #require(service.latestListener)
    listener.onState(state: makeStateWithEvents(slidWindow))
    for _ in 0..<40 where model.snapshot.events.first?.seq != 650 {
        await Task.yield()
    }
    #expect(model.filteredEvents.count == 20)
    #expect(model.filteredEvents.last?.seq == 10)
}

@Test @MainActor func setupReadinessDistinguishesUnavailableUnscannedPartialReadyAndGaps() {
    func stateWithSetup(_ setup: FfiSetupSnapshot?) -> FfiBoardState {
        let base = FixtureData.initialState.snapshot
        return FfiBoardState(
            revision: nextTestStateRevision(),
            connection: .live,
            snapshot: FfiBoardSnapshot(
                fetchedAt: base.fetchedAt,
                status: base.status,
                stats: base.stats,
                queue: base.queue,
                recentDone: base.recentDone,
                doneHours: base.doneHours,
                lanes: base.lanes,
                asks: base.asks,
                events: base.events,
                issues: base.issues,
                setup: setup,
                jobs: base.jobs
            ),
            stale: false,
            refreshNeeded: false,
            lastError: nil,
            sseReconnects: 0,
            lastEventId: "ev-setup"
        )
    }

    // Missing setup payload (e.g. GET /api/v1/setup failed or unsupported) must NOT report ready.
    let unavailableModel = makeModel(service: FixtureBoardService(state: stateWithSetup(nil)))
    #expect(unavailableModel.setupReadiness == .unavailable)
    #expect(unavailableModel.setupReadiness.headline == "Setup scan unavailable")
    #expect(unavailableModel.setupReadiness.shortSummary == "Unavailable")
    #expect(unavailableModel.setupReadiness.headline != "All repos ready")

    // Empty setup repo list -> unscanned.
    let emptyModel = makeModel(service: FixtureBoardService(state: stateWithSetup(FfiSetupSnapshot(repos: []))))
    #expect(emptyModel.setupReadiness == .unscanned)
    #expect(emptyModel.setupReadiness.headline == "No setup scans yet")
    #expect(emptyModel.setupReadiness.shortSummary == "No scans yet")

    // Repos present without any scan timestamp and zero gaps -> unscanned.
    let unscannedRepos = FfiSetupSnapshot(repos: [
        FfiRepoSetup(repo: "drover-ui", scannedAt: nil, gaps: [])
    ])
    let unscannedModel = makeModel(service: FixtureBoardService(state: stateWithSetup(unscannedRepos)))
    #expect(unscannedModel.setupReadiness == .unscanned)

    // Mix of scanned and unscanned repos with zero gaps -> partial.
    let partialSetup = FfiSetupSnapshot(repos: [
        FfiRepoSetup(repo: "drover-ui", scannedAt: FixtureData.now - 60, gaps: []),
        FfiRepoSetup(repo: "drover", scannedAt: nil, gaps: []),
    ])
    let partialModel = makeModel(service: FixtureBoardService(state: stateWithSetup(partialSetup)))
    #expect(partialModel.setupReadiness == .partial(scanned: 1, total: 2))
    #expect(partialModel.setupReadiness.headline == "1/2 repos scanned · 0 gaps")

    // All reported repos scanned with zero gaps -> ready.
    let readySetup = FfiSetupSnapshot(repos: [
        FfiRepoSetup(repo: "drover-ui", scannedAt: FixtureData.now - 60, gaps: []),
        FfiRepoSetup(repo: "drover", scannedAt: FixtureData.now - 60, gaps: []),
    ])
    let readyModel = makeModel(service: FixtureBoardService(state: stateWithSetup(readySetup)))
    #expect(readyModel.setupReadiness == .ready(scannedRepos: 2))
    #expect(readyModel.setupReadiness.headline == "All repos ready")

    // Reported gaps -> gaps(total, required).
    let gapsModel = makeModel()
    #expect(gapsModel.setupReadiness == .gaps(total: 1, required: 0))
    #expect(gapsModel.setupReadiness.headline == "1 readiness gap(s) (0 required)")
}

@Test @MainActor func loadOlderEventsRetainsNewerFilteredPagesAfterSparseRepoFillsRetentionCap() async throws {
    let sparseAnvil = (1...100).reversed().map { makeEvent(seq: Int64($0), repo: "anvil", kind: "merged") }
    let droverArchive = (301...600).reversed().map { makeEvent(seq: Int64($0), repo: "drover-ui", kind: "checks") }
    let fullArchive = (droverArchive + sparseAnvil).sorted { $0.seq > $1.seq }
    let initialWindow = (501...600).reversed().map { makeEvent(seq: Int64($0), repo: "drover-ui", kind: "checks") }

    let service = ControlledBoardService(
        url: "https://cross-filter-cap.example",
        state: makeStateWithEvents(initialWindow),
        eventArchive: fullArchive
    )
    let model = BoardModel(
        service: service,
        isDemoMode: false,
        credentials: MemoryCredentials(),
        preferencesStore: MemoryPreferences(),
        maxRetainedEvents: 100,
        maxPagedEvents: 100
    )
    await model.start()
    defer { model.stop() }

    // 1. Fill maxPagedEvents (100) with older history from a sparse repository (`anvil`: seqs 1...100).
    model.repoFilter = .one("anvil")
    await model.loadOlderEvents()
    #expect(model.filteredEvents.map(\.seq) == Array((51...100).reversed()))
    await model.loadOlderEvents()
    #expect(model.filteredEvents.map(\.seq) == Array((1...100).reversed()))

    // 2. Switch to a repository with newer history (`drover-ui`: seqs 301...500) and paginate.
    // The newly fetched page (451...500) must be retained instead of evicted behind `anvil` (1...100).
    model.repoFilter = .one("drover-ui")
    await model.loadOlderEvents()
    #expect(model.filteredEvents.contains(where: { $0.seq == 500 }))
    #expect(model.filteredEvents.contains(where: { $0.seq == 451 }))
    #expect(model.filteredEvents.count == 150)

    await model.loadOlderEvents()
    #expect(model.filteredEvents.contains(where: { $0.seq == 450 }))
    #expect(model.filteredEvents.contains(where: { $0.seq == 401 }))
    #expect(model.filteredEvents.count == 200)

    // 3. Switching back to `anvil` (whose paged events were evicted) must reset its cursor so
    // loading older re-fetches `anvil` history instead of reporting "No older events".
    model.repoFilter = .one("anvil")
    #expect(model.filteredEvents.isEmpty)
    await model.loadOlderEvents()
    #expect(model.filteredEvents.map(\.seq) == Array((51...100).reversed()))
}

@Test @MainActor func switchingServersAndDisconnectingResetConnectionScopedFilters() async throws {
    let creds = MemoryCredentials(initial: StoredServer(url: "https://server-a.example", token: "tok-a"))
    let serverA = ControlledBoardService(url: "https://server-a.example")
    let serverB = ControlledBoardService(url: "https://server-b.example")

    let model = BoardModel(
        service: serverA,
        isDemoMode: false,
        credentials: creds,
        preferencesStore: MemoryPreferences(),
        serviceFactory: { cfg in
            #expect(cfg.baseUrl == "https://server-b.example")
            return serverB
        }
    )

    // Apply connection-specific filters and selections on server A.
    model.repoFilter = .one("repo-only-on-server-a")
    model.selectedEventKind = "custom-kind"
    model.searchText = "needle"
    model.selectedQueueItem = serverA.currentState().snapshot.queue.first
    model.showBacklog = true
    model.showNewIssue = true
    #expect(model.filteredQueue.isEmpty)
    #expect(!model.openAsks.isEmpty) // Owner asks remain visible across repository filters.

    // Connecting to server B must clear stale filters so server B's queue and asks are visible.
    try await model.connect(url: "https://server-b.example", token: "tok-b")
    defer { model.stop() }
    #expect(model.serverURL == "https://server-b.example")
    #expect(model.repoFilter == .active)
    #expect(model.selectedEventKind == nil)
    #expect(model.searchText.isEmpty)
    #expect(model.selectedQueueItem == nil)
    #expect(!model.showBacklog)
    #expect(!model.showNewIssue)
    #expect(!model.filteredQueue.isEmpty)
    #expect(!model.openAsks.isEmpty)

    // Switching to demo fixtures must also clear stale filters.
    model.repoFilter = .one("repo-only-on-server-b")
    model.selectedEventKind = "merged"
    model.searchText = "filter"
    await model.useDemoFixtures()
    #expect(model.isDemoMode)
    #expect(model.repoFilter == .active)
    #expect(model.selectedEventKind == nil)
    #expect(model.searchText.isEmpty)
    #expect(!model.filteredQueue.isEmpty)

    // Disconnecting must clear connection-specific filters too.
    model.repoFilter = .one("drover-ui")
    model.selectedEventKind = "checks"
    model.searchText = "query"
    model.disconnect()
    #expect(model.repoFilter == .active)
    #expect(model.selectedEventKind == nil)
    #expect(model.searchText.isEmpty)
    #expect(model.service == nil)
    #expect(model.showServerSetup)
}

@Test @MainActor func connectRejectsUnhealthyServerWithoutReplacingConnectionOrSavingCredentials() async throws {
    let initialCreds = StoredServer(url: "https://healthy-a.example", token: "tok-a")
    let creds = MemoryCredentials(initial: initialCreds)
    let serverA = ControlledBoardService(url: "https://healthy-a.example")
    let unhealthyB = ControlledBoardService(
        url: "https://unhealthy-b.example",
        healthOverride: FfiHealth(ok: false, version: "0.9.0", sha: "badbeef")
    )
    let healthyC = ControlledBoardService(
        url: "https://healthy-c.example",
        healthOverride: FfiHealth(ok: true, version: "0.9.1", sha: "goodcaf")
    )

    let model = BoardModel(
        service: serverA,
        isDemoMode: false,
        credentials: creds,
        preferencesStore: MemoryPreferences(),
        serviceFactory: { cfg in
            cfg.baseUrl == "https://unhealthy-b.example" ? unhealthyB : healthyC
        }
    )
    model.showServerSetup = true
    model.repoFilter = .one("drover-ui")

    // HTTP 200 with {"ok": false} must throw and leave existing connection, credentials, and UI untouched.
    await #expect(throws: FfiError.self) {
        try await model.connect(url: "https://unhealthy-b.example", token: "tok-b")
    }
    #expect(model.service === serverA)
    #expect(model.serverURL == "https://healthy-a.example")
    #expect(creds.load() == initialCreds)
    #expect(model.showServerSetup)
    #expect(model.toast == nil)
    #expect(model.selectedRepo == "drover-ui")

    // A healthy server ({"ok": true}) replaces the connection, saves credentials, and clears setup/filters.
    try await model.connect(url: "https://healthy-c.example", token: "tok-c")
    defer { model.stop() }
    #expect(model.service === healthyC)
    #expect(model.serverURL == "https://healthy-c.example")
    #expect(creds.load() == StoredServer(url: "https://healthy-c.example", token: "tok-c"))
    #expect(!model.showServerSetup)
    #expect(model.toast?.tone == .good)
    #expect(model.repoFilter == .active)
}

@Test @MainActor func liveWindowTrimInvalidatesAffectedPaginationCursorsWithoutSkippingHistory() async throws {
    let fullArchive = (1...270).reversed().map { seq -> FfiEventRecord in
        let repo = (seq <= 50 && seq % 5 == 0) ? "anvil" : "drover-ui"
        return makeEvent(seq: Int64(seq), repo: repo, kind: "checks")
    }
    let initialWindow = fullArchive.filter { $0.seq >= 121 && $0.seq <= 220 }

    let service = ControlledBoardService(
        url: "https://live-trim.example",
        state: makeStateWithEvents(initialWindow),
        eventArchive: fullArchive
    )
    let model = BoardModel(
        service: service,
        isDemoMode: false,
        credentials: MemoryCredentials(),
        preferencesStore: MemoryPreferences(),
        maxRetainedEvents: 100,
        maxPagedEvents: 100
    )
    model.repoFilter = .all
    await model.start()
    defer { model.stop() }
    #expect(model.allEvents.map(\.seq) == Array((121...220).reversed()))

    // Paginate once from the initial live window (121...220) -> loads 71...120 and sets cursor to 71.
    await model.loadOlderEvents()
    #expect(service.fetchedBeforeSeqs == [121])
    #expect(model.allEvents.map(\.seq) == Array((71...220).reversed()))

    // Also paginate sparse `anvil` events (5, 10, ..., 50) while live window has only `drover-ui`.
    model.repoFilter = .one("anvil")
    await model.loadOlderEvents()
    #expect(model.filteredEvents.map(\.seq) == stride(from: 50, through: 5, by: -5).map { Int64($0) })
    model.repoFilter = .all

    // Live window advances to 171...270 (all `drover-ui`), trimming live events 121...170.
    let advancedWindow = fullArchive.filter { $0.seq >= 171 && $0.seq <= 270 }
    let listener = try #require(service.latestListener)
    listener.onState(state: makeStateWithEvents(advancedWindow))
    for _ in 0..<40 where model.snapshot.events.first?.seq != 270 {
        await Task.yield()
    }
    #expect(model.snapshot.events.map(\.seq).min() == 171)

    // Next unfiltered pagination MUST request before_seq=171 (not stale 71) so 121...170 are not skipped.
    await model.loadOlderEvents()
    #expect(service.fetchedBeforeSeqs.last == 171)
    for seq in Int64(121)...Int64(170) {
        #expect(model.allEvents.contains(where: { $0.seq == seq }))
    }

    // Unaffected sparse `anvil` cursor (5) stays intact because no `anvil` events were trimmed from 121...170.
    model.repoFilter = .one("anvil")
    await model.loadOlderEvents()
    #expect(service.fetchedBeforeSeqs.last == 5)
}

@Test @MainActor func permanentStreamErrorsStopReconnectsAndRepeatedFailuresBackOffDespiteSuccessfulRefresh() async throws {
    // 1. HTTP 404 (matching Rust `ClientError::stops_stream()`) must NOT schedule any reconnect.
    for terminalError in [
        FfiError.Http(status: 404, message: "not found"),
        FfiError.Http(status: 403, message: "forbidden"),
        FfiError.Local(message: "the board stream stopped after a panic"),
        FfiError.BadUrl(url: "http://bad.invalid"),
    ] {
        let service = ControlledBoardService(url: "https://terminal.example")
        let clock = TestReconnectClock()
        let model = BoardModel(
            service: service,
            isDemoMode: false,
            credentials: MemoryCredentials(),
            preferencesStore: MemoryPreferences(),
            reconnectBaseDelay: .seconds(2),
            reconnectSleep: { try await clock.sleep($0) }
        )
        await model.start()
        defer { model.stop() }
        #expect(service.subscribeCount == 1)

        let listener = try #require(service.latestListener)
        listener.onEnd(error: terminalError)
        for _ in 0..<40 where model.boardState.connection != .disconnected {
            await Task.yield()
        }
        #expect(model.boardState.connection == .disconnected)
        #expect(service.subscribeCount == 1)
        #expect(!clock.hasPendingSleep)
        #expect(clock.recordedDelays.isEmpty)
    }

    // 2. When HTTP snapshot refreshes succeed but SSE immediately fails before going `.live`,
    // backoff MUST escalate (2s -> 4s -> 8s) instead of resetting to 2s on every snapshot refresh.
    let service = ControlledBoardService(url: "https://backoff.example")
    let clock = TestReconnectClock()
    let model = BoardModel(
        service: service,
        isDemoMode: false,
        credentials: MemoryCredentials(),
        preferencesStore: MemoryPreferences(),
        reconnectBaseDelay: .seconds(2),
        reconnectSleep: { try await clock.sleep($0) }
    )
    await model.start()
    defer { model.stop() }

    let l1 = try #require(service.latestListener)
    l1.onEnd(error: FfiError.Http(status: 503, message: "stream unavailable"))
    #expect(await clock.waitForScheduledDelay() == .seconds(2))
    clock.advance()

    for _ in 0..<80 where service.subscribeCount < 2 {
        await Task.yield()
    }
    let l2 = try #require(service.latestListener)
    l2.onEnd(error: FfiError.Http(status: 503, message: "stream unavailable"))
    #expect(await clock.waitForScheduledDelay() == .seconds(4))
    clock.advance()

    for _ in 0..<80 where service.subscribeCount < 3 {
        await Task.yield()
    }
    let l3 = try #require(service.latestListener)
    l3.onEnd(error: FfiError.Http(status: 503, message: "stream unavailable"))
    #expect(await clock.waitForScheduledDelay() == .seconds(8))
    #expect(clock.recordedDelays == [.seconds(2), .seconds(4), .seconds(8)])
}

@Test @MainActor func cancelledConnectAttemptDoesNotSwitchServerOrOverwriteCredentials() async throws {
    let initialCreds = StoredServer(url: "https://server-a.example", token: "tok-a")
    let creds = MemoryCredentials(initial: initialCreds)
    let serverA = ControlledBoardService(url: "https://server-a.example")
    let slowServerB = ControlledBoardService(
        url: "https://server-b.example",
        healthOverride: FfiHealth(ok: true, version: "1.0.0", sha: "bbbbbbb")
    )
    let slowServerC = ControlledBoardService(
        url: "https://server-c.example",
        healthOverride: FfiHealth(ok: true, version: "1.0.0", sha: "ccccccc")
    )
    let fastServerD = ControlledBoardService(
        url: "https://server-d.example",
        healthOverride: FfiHealth(ok: true, version: "1.0.0", sha: "ddddddd")
    )

    let model = BoardModel(
        service: serverA,
        isDemoMode: false,
        credentials: creds,
        preferencesStore: MemoryPreferences(),
        serviceFactory: { cfg in
            switch cfg.baseUrl {
            case "https://server-b.example": return slowServerB
            case "https://server-c.example": return slowServerC
            default: return fastServerD
            }
        }
    )
    model.showServerSetup = true

    // 1. Cancel via `cancelPendingConnect()` (sheet Cancel button / dismiss) while health check is in flight.
    slowServerB.enableHealthBarrier()
    let attemptB = Task {
        try await model.connect(url: "https://server-b.example", token: "tok-b")
    }
    await slowServerB.waitUntilHealthEntered()
    #expect(model.hasPendingConnect)

    model.cancelPendingConnect()
    #expect(!model.hasPendingConnect)
    slowServerB.releaseHealth()

    await #expect(throws: CancellationError.self) {
        try await attemptB.value
    }
    #expect(model.service === serverA)
    #expect(model.serverURL == "https://server-a.example")
    #expect(creds.load() == initialCreds)
    #expect(model.showServerSetup)
    #expect(model.toast == nil)

    // 2. Cancel via Swift `Task.cancel()` while health check ignores cooperative cancellation and returns ok=true.
    slowServerC.enableHealthBarrier()
    let attemptC = Task {
        try await model.connect(url: "https://server-c.example", token: "tok-c")
    }
    await slowServerC.waitUntilHealthEntered()
    attemptC.cancel()
    slowServerC.releaseHealth()

    await #expect(throws: CancellationError.self) {
        try await attemptC.value
    }
    #expect(model.service === serverA)
    #expect(model.serverURL == "https://server-a.example")
    #expect(creds.load() == initialCreds)

    // 3. A superseding connect attempt invalidates an earlier in-flight attempt even if the earlier one returns later.
    slowServerB.enableHealthBarrier()
    let staleAttempt = Task {
        try await model.connect(url: "https://server-b.example", token: "tok-b")
    }
    await slowServerB.waitUntilHealthEntered()

    try await model.connect(url: "https://server-d.example", token: "tok-d")
    defer { model.stop() }
    slowServerB.releaseHealth()

    await #expect(throws: CancellationError.self) {
        try await staleAttempt.value
    }
    #expect(model.service === fastServerD)
    #expect(model.serverURL == "https://server-d.example")
    #expect(creds.load() == StoredServer(url: "https://server-d.example", token: "tok-d"))
    #expect(!model.showServerSetup)
}

/// Reusable single-shot async gate for deterministic out-of-order response tests.
private final class AsyncGate: @unchecked Sendable {
    private let lock = NSLock()
    private var entered = false
    private var released = false
    private var enteredWaiter: CheckedContinuation<Void, Never>?
    private var releaseWaiter: CheckedContinuation<Void, Never>?

    func enterAndWait() async {
        let notify: CheckedContinuation<Void, Never>? = lock.withLock {
            entered = true
            let w = enteredWaiter
            enteredWaiter = nil
            return w
        }
        notify?.resume()

        await withCheckedContinuation { (cont: CheckedContinuation<Void, Never>) in
            let alreadyReleased: Bool = lock.withLock {
                if released { return true }
                releaseWaiter = cont
                return false
            }
            if alreadyReleased {
                cont.resume()
            }
        }
    }

    func waitUntilEntered() async {
        await withCheckedContinuation { (cont: CheckedContinuation<Void, Never>) in
            let alreadyEntered: Bool = lock.withLock {
                if entered { return true }
                enteredWaiter = cont
                return false
            }
            if alreadyEntered {
                cont.resume()
            }
        }
    }

    func release() {
        let waiter: CheckedContinuation<Void, Never>? = lock.withLock {
            released = true
            let w = releaseWaiter
            releaseWaiter = nil
            return w
        }
        waiter?.resume()
    }
}

private final class LockedCounter: @unchecked Sendable {
    private let lock = NSLock()
    private var value = 0
    func next() -> Int {
        lock.withLock {
            value += 1
            return value
        }
    }
}

private func makeDoneWindowState(doneHours: UInt64, doneIssues: [UInt64], revision: UInt64? = nil) -> FfiBoardState {
    let base = FixtureData.initialState.snapshot
    let items = doneIssues.map { num in
        FfiRecentDone(
            repo: "drover-ui",
            issue: num,
            title: "Done #\(num) (\(doneHours)h)",
            prNumber: num + 100,
            mergeSha: "sha\(num)",
            mergedAt: FixtureData.now - 3_600
        )
    }
    return FfiBoardState(
        revision: revision ?? nextTestStateRevision(),
        connection: .live,
        snapshot: FfiBoardSnapshot(
            fetchedAt: FixtureData.now,
            status: base.status,
            stats: base.stats,
            queue: base.queue,
            recentDone: items,
            doneHours: doneHours,
            lanes: base.lanes,
            asks: base.asks,
            events: base.events,
            issues: base.issues,
            setup: base.setup,
            jobs: base.jobs
        ),
        stale: false,
        refreshNeeded: false,
        lastError: nil,
        sseReconnects: 0,
        lastEventId: "ev-done-\(doneHours)"
    )
}

@Test @MainActor func rapidDoneWindowSwitchesDiscardOutOfOrderResponsesAndPreserveLatestWindow() async throws {
    let service = ControlledBoardService(url: "https://done-window.example")
    let model = makeModel(service: service)
    await model.start()
    defer { model.stop() }
    #expect(service.recordedSubscribeDoneHours == [24])

    // 1. Slow 48h refresh starts first, fast 7d refresh finishes second; when slow 48h finishes last,
    // the 7d results and 7d live subscription must remain intact.
    let slow48Gate = AsyncGate()
    service.setRefreshHandler { doneHours, _ in
        if doneHours == 48 {
            await slow48Gate.enterAndWait()
            return makeDoneWindowState(doneHours: 48, doneIssues: [480])
        }
        return makeDoneWindowState(doneHours: doneHours, doneIssues: [700, 701])
    }

    let firstChange = Task { await model.setDoneWindow(.twoDays) }
    await slow48Gate.waitUntilEntered()
    #expect(model.isRefreshing)

    await model.setDoneWindow(.week)
    #expect(model.preferences.doneWindow == .week)
    #expect(model.snapshot.doneHours == 168)
    #expect(model.snapshot.recentDone.map(\.issue) == [700, 701])
    #expect(!model.isRefreshing)
    #expect(service.recordedSubscribeDoneHours == [24, 168])

    slow48Gate.release()
    await firstChange.value

    #expect(model.preferences.doneWindow == .week)
    #expect(model.snapshot.doneHours == 168)
    #expect(model.snapshot.recentDone.map(\.issue) == [700, 701])
    #expect(!model.isRefreshing)
    #expect(model.toast == nil)
    #expect(service.recordedSubscribeDoneHours == [24, 168])

    // 2. A slow superseded 24h refresh that throws an error must NOT surface a stale error toast
    // after a newer 7d refresh succeeds.
    let failing24Gate = AsyncGate()
    service.setRefreshHandler { doneHours, _ in
        if doneHours == 24 {
            await failing24Gate.enterAndWait()
            throw FfiError.Network(message: "stale 24h timeout", offline: false)
        }
        return makeDoneWindowState(doneHours: doneHours, doneIssues: [702])
    }

    let staleErrorTask = Task { await model.setDoneWindow(.day) }
    await failing24Gate.waitUntilEntered()

    await model.setDoneWindow(.week)
    #expect(model.snapshot.doneHours == 168)
    #expect(model.snapshot.recentDone.map(\.issue) == [702])

    failing24Gate.release()
    await staleErrorTask.value
    #expect(model.toast == nil)
    #expect(model.preferences.doneWindow == .week)
    #expect(model.snapshot.recentDone.map(\.issue) == [702])

    // 3. Rapid 48h (slow #1) -> 7d (fast) -> 48h (slow #2): when slow #1 completes before slow #2,
    // slow #1 must NOT apply stale 48h data or prematurely restart the subscription before slow #2 completes.
    let slow48FirstGate = AsyncGate()
    let slow48SecondGate = AsyncGate()
    let counter48 = LockedCounter()
    service.setRefreshHandler { doneHours, _ in
        if doneHours == 48 {
            let n = counter48.next()
            if n == 1 {
                await slow48FirstGate.enterAndWait()
                return makeDoneWindowState(doneHours: 48, doneIssues: [481])
            }
            await slow48SecondGate.enterAndWait()
            return makeDoneWindowState(doneHours: 48, doneIssues: [482])
        }
        return makeDoneWindowState(doneHours: doneHours, doneIssues: [703])
    }

    let subsBeforeABA = service.recordedSubscribeDoneHours.count
    let abaFirst = Task { await model.setDoneWindow(.twoDays) }
    await slow48FirstGate.waitUntilEntered()

    await model.setDoneWindow(.week)
    #expect(model.snapshot.recentDone.map(\.issue) == [703])

    let abaSecond = Task { await model.setDoneWindow(.twoDays) }
    await slow48SecondGate.waitUntilEntered()
    let subsWhileSecondPending = service.recordedSubscribeDoneHours.count

    slow48FirstGate.release()
    await abaFirst.value
    // Slow #1 must NOT overwrite with 481 or start a subscription while slow #2 is still pending.
    #expect(model.snapshot.recentDone.map(\.issue) == [703])
    #expect(service.recordedSubscribeDoneHours.count == subsWhileSecondPending)
    #expect(model.isRefreshing)

    slow48SecondGate.release()
    await abaSecond.value
    #expect(model.preferences.doneWindow == .twoDays)
    #expect(model.snapshot.doneHours == 48)
    #expect(model.snapshot.recentDone.map(\.issue) == [482])
    #expect(!model.isRefreshing)
    #expect(service.recordedSubscribeDoneHours.count == subsBeforeABA + 2)
    #expect(service.recordedSubscribeDoneHours.last == 48)
}

@Test @MainActor func scheduledJobsSupportRunJobErrorsGracefulDegradationAndRepoGrouping() async throws {
    // 1. Server without `/api/v1/jobs` (jobs == nil) degrades gracefully.
    let base = FixtureData.initialState.snapshot
    let unsupportedState = FfiBoardState(
        revision: nextTestStateRevision(),
        connection: .live,
        snapshot: FfiBoardSnapshot(
            fetchedAt: base.fetchedAt,
            status: base.status,
            stats: base.stats,
            queue: base.queue,
            recentDone: base.recentDone,
            doneHours: base.doneHours,
            lanes: base.lanes,
            asks: base.asks,
            events: base.events,
            issues: base.issues,
            setup: base.setup,
            jobs: nil
        ),
        stale: false,
        refreshNeeded: false,
        lastError: nil,
        sseReconnects: 0,
        lastEventId: "ev-no-jobs"
    )
    let unsupportedModel = makeModel(service: FixtureBoardService(state: unsupportedState))
    #expect(!unsupportedModel.jobsSupported)
    #expect(unsupportedModel.jobs == nil)

    // 2. Jobs supported: repo grouping, individual runJob success, duplicate-run guard, and HTTP errors.
    let service = ControlledBoardService(url: "https://jobs.example")
    let model = makeModel(service: service)
    #expect(model.jobsSupported)
    let grouped = model.groupedJobs(now: FixtureData.now)
    #expect(grouped.active.map(\.repo) == ["drover-ui", "drover"])
    #expect(grouped.paused.map(\.repo) == ["anvil"])

    let ratchetJob = try #require(model.jobs?.first(where: { $0.job == "speed-app" }))

    // Duplicate-run guard while request is in flight.
    service.enableMutationBarrier()
    let firstRun = Task { await model.runJob(ratchetJob) }
    await service.waitUntilMutationEntered()
    #expect(model.runningJobKeys.contains(ratchetJob.id))
    await model.runJob(ratchetJob)
    #expect(service.recordedJobRuns.count == 1)

    service.releaseMutation()
    await firstRun.value
    #expect(!model.runningJobKeys.contains(ratchetJob.id))
    #expect(service.recordedJobRuns.count == 1)
    #expect(service.recordedJobRuns[0].repo == "drover-ui")
    #expect(service.recordedJobRuns[0].job == "speed-app")
    #expect(service.recordedJobRuns[0].force)
    #expect(model.toast?.tone == .good)
    #expect(model.toast?.text == "Started drover-ui/speed-app")

    // HTTP 409 already running -> warning toast + refresh.
    let refreshesBefore409 = service.refreshCount
    service.setRunJobOverride(.failure(.Http(status: 409, message: "already running")))
    await model.runJob(ratchetJob)
    #expect(model.toast?.tone == .neutral)
    #expect(model.toast?.text.contains("already running") == true)
    #expect(service.refreshCount == refreshesBefore409 + 1)

    // HTTP 404 / 501 unsupported -> warning toast without noisy error.
    service.setRunJobOverride(.failure(.Http(status: 404, message: "not found")))
    await model.runJob(ratchetJob)
    #expect(model.toast?.tone == .bad)
    #expect(model.toast?.text.contains("not available") == true)

    // Explicit `{"ok":false}` body -> bad toast.
    service.setRunJobOverride(.success(#"{"ok":false,"error":"repo locked"}"#))
    await model.runJob(ratchetJob)
    #expect(model.toast?.tone == .bad)
    #expect(model.toast?.text.contains("speed-app failed") == true)
}

@Test @MainActor func disconnectClearsOfflineCacheAndCredentialChangeInvalidatesCachedSnapshot() async throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(
        "drover-ui-disconnect-cache-\(UUID().uuidString)",
        isDirectory: true
    )
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: dir) }
    let cacheURL = dir.appendingPathComponent("board-cache.json")
    try Data("{\"version\":2,\"stale\":true}".utf8).write(to: cacheURL)
    #expect(FileManager.default.fileExists(atPath: cacheURL.path))

    let creds = MemoryCredentials(initial: StoredServer(url: "https://server.example", token: "token-a"))
    let accountA = ControlledBoardService(url: "https://server.example")
    let accountB = ControlledBoardService(url: "https://server.example")
    let model = BoardModel(
        service: accountA,
        isDemoMode: false,
        credentials: creds,
        preferencesStore: MemoryPreferences(),
        cachePath: cacheURL.path,
        serviceFactory: { _ in accountB }
    )

    // 1. Disconnecting must invalidate the service cache AND delete the on-disk offline snapshot.
    model.disconnect()
    #expect(accountA.clearCacheCount == 1)
    #expect(creds.load() == nil)
    #expect(!FileManager.default.fileExists(atPath: cacheURL.path))

    // 2. Switching credentials on the same server URL via connect() must invalidate the prior account's cache,
    // while reconnecting with the identical URL + token preserves it.
    let creds2 = MemoryCredentials(initial: StoredServer(url: "https://server.example", token: "token-a"))
    let sameAccount = ControlledBoardService(url: "https://server.example")
    let otherAccount = ControlledBoardService(url: "https://server.example")
    try Data("{\"version\":2,\"account\":\"a\"}".utf8).write(to: cacheURL)

    let model2 = BoardModel(
        service: sameAccount,
        isDemoMode: false,
        credentials: creds2,
        preferencesStore: MemoryPreferences(),
        cachePath: cacheURL.path,
        serviceFactory: { cfg in
            cfg.bearerToken == "token-a" ? sameAccount : otherAccount
        }
    )

    try await model2.connect(url: "https://server.example/", token: "token-a")
    #expect(sameAccount.clearCacheCount == 0)
    #expect(FileManager.default.fileExists(atPath: cacheURL.path))

    try await model2.connect(url: "https://server.example", token: "token-b")
    defer { model2.stop() }
    #expect(sameAccount.clearCacheCount == 1)
    #expect(!FileManager.default.fileExists(atPath: cacheURL.path))
    #expect(creds2.load() == StoredServer(url: "https://server.example", token: "token-b"))
}

@Test @MainActor func manualRefreshOverlapWithInFlightReconnectDoesNotStallAutoReconnect() async throws {
    let service = ControlledBoardService(url: "https://overlap-reconnect.example")
    let clock = TestReconnectClock()
    let model = BoardModel(
        service: service,
        isDemoMode: false,
        credentials: MemoryCredentials(),
        preferencesStore: MemoryPreferences(),
        reconnectBaseDelay: .seconds(2),
        reconnectSleep: { try await clock.sleep($0) }
    )

    await model.start()
    defer { model.stop() }
    #expect(service.subscribeCount == 1)

    // 1. Stream ends -> reconnect fires and blocks in refresh() -> overlapping manual refresh() fails transiently.
    // Even though manual refresh supersedes the in-flight reconnect token, automatic reconnect must reschedule
    // instead of stalling with no subscription and no pending retry.
    let reconnectGate = AsyncGate()
    let overlapCalls = LockedCounter()
    service.setRefreshHandler { _, _ in
        let n = overlapCalls.next()
        if n == 1 {
            // In-flight reconnect attempt blocks until after the overlapping manual refresh has failed.
            await reconnectGate.enterAndWait()
            return makeStateWithEvents(FixtureData.sampleEvents)
        }
        if n == 2 {
            // Overlapping manual refresh fails transiently while daemon is still down.
            throw FfiError.Network(message: "manual refresh timeout", offline: false)
        }
        // Subsequent scheduled reconnect retry succeeds.
        return makeStateWithEvents(FixtureData.sampleEvents)
    }

    let firstListener = try #require(service.latestListener)
    firstListener.onEnd(error: FfiError.Network(message: "connection reset", offline: false))

    let delay1 = await clock.waitForScheduledDelay()
    #expect(delay1 == .seconds(2))
    clock.advance()
    await reconnectGate.waitUntilEntered()
    #expect(model.boardState.connection == .reconnecting)

    // Overlapping manual refresh supersedes the reconnect's token and fails with a transient error.
    await model.refresh()
    #expect(!model.isRefreshing)
    #expect(model.boardState.connection == .disconnected)
    #expect(model.toast?.tone == .bad)

    // Release the superseded reconnect attempt; it must NOT clobber or cancel the newly scheduled retry.
    reconnectGate.release()
    let delay2 = await clock.waitForScheduledDelay()
    #expect(delay2 == .seconds(4))
    clock.advance()

    for _ in 0..<80 where service.subscribeCount < 2 {
        await Task.yield()
    }
    #expect(service.subscribeCount == 2)
    #expect(!model.boardState.stale)

    // 2. Reverse overlap: manual refresh is in flight when a scheduled reconnect fires and supersedes it.
    // `isRefreshing` must clear when the superseded manual refresh finishes instead of staying stuck `true`.
    let secondListener = try #require(service.latestListener)
    secondListener.onConnection(state: .live)
    for _ in 0..<40 where model.boardState.connection != .live {
        await Task.yield()
    }
    secondListener.onEnd(error: FfiError.Network(message: "reset again", offline: false))
    let delay3 = await clock.waitForScheduledDelay()
    #expect(delay3 == .seconds(2))

    let manualGate = AsyncGate()
    let reverseCalls = LockedCounter()
    service.setRefreshHandler { _, _ in
        let n = reverseCalls.next()
        if n == 1 {
            await manualGate.enterAndWait()
            throw FfiError.Network(message: "superseded manual failure", offline: false)
        }
        return makeStateWithEvents(FixtureData.sampleEvents)
    }

    let manualTask = Task { await model.refresh() }
    await manualGate.waitUntilEntered()
    #expect(model.isRefreshing)

    // Advance scheduled reconnect while manual refresh is still blocked.
    clock.advance()
    for _ in 0..<80 where service.subscribeCount < 3 {
        await Task.yield()
    }
    #expect(service.subscribeCount == 3)

    manualGate.release()
    await manualTask.value
    #expect(!model.isRefreshing)
    #expect(service.subscribeCount == 3)

    // 3. Terminal 401 on an overlapping manual refresh stops auto-reconnect cleanly.
    let thirdListener = try #require(service.latestListener)
    thirdListener.onConnection(state: .live)
    for _ in 0..<40 where model.boardState.connection != .live {
        await Task.yield()
    }
    thirdListener.onEnd(error: FfiError.Network(message: "transient drop", offline: false))
    let delay4 = await clock.waitForScheduledDelay()
    #expect(delay4 == .seconds(2))

    let terminalReconnectGate = AsyncGate()
    let terminalCalls = LockedCounter()
    service.setRefreshHandler { _, _ in
        let n = terminalCalls.next()
        if n == 1 {
            await terminalReconnectGate.enterAndWait()
            return makeStateWithEvents(FixtureData.sampleEvents)
        }
        throw FfiError.Http(status: 401, message: "unauthorized")
    }

    clock.advance()
    await terminalReconnectGate.waitUntilEntered()
    await model.refresh()
    terminalReconnectGate.release()
    for _ in 0..<20 {
        await Task.yield()
    }

    #expect(model.boardState.connection == .disconnected)
    #expect(!clock.hasPendingSleep)
    #expect(service.subscribeCount == 3)
}

/// Minimal loopback HTTP server for testing `BoardModel` backed by a real `DroverFfiClient`.
private final class SlidingEventsHttpServer: @unchecked Sendable {
    private let serverFd: Int32
    let port: UInt16
    private let lock = NSLock()
    private var stopped = false
    private let windows: [ClosedRange<Int64>?]
    private let archive: [Int64]
    private var windowIndex = 0
    private var beforeSeqQueries: [Int64] = []

    var recordedBeforeSeqs: [Int64] { lock.withLock { beforeSeqQueries } }

    init(windows: [ClosedRange<Int64>?], archiveRange: ClosedRange<Int64>) throws {
        self.windows = windows
        self.archive = Array(archiveRange.reversed())

        let fd = Darwin.socket(AF_INET, SOCK_STREAM, 0)
        guard fd >= 0 else { throw POSIXError(.EIO) }
        var yes: Int32 = 1
        _ = setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &yes, socklen_t(MemoryLayout<Int32>.size))

        var addr = sockaddr_in()
        addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = 0
        addr.sin_addr = in_addr(s_addr: inet_addr("127.0.0.1"))

        let bound = withUnsafePointer(to: &addr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sockPtr in
                Darwin.bind(fd, sockPtr, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        guard bound == 0, Darwin.listen(fd, 32) == 0 else {
            Darwin.close(fd)
            throw POSIXError(.EADDRINUSE)
        }

        var boundAddr = sockaddr_in()
        var addrLen = socklen_t(MemoryLayout<sockaddr_in>.size)
        _ = withUnsafeMutablePointer(to: &boundAddr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sockPtr in
                Darwin.getsockname(fd, sockPtr, &addrLen)
            }
        }
        self.serverFd = fd
        self.port = UInt16(bigEndian: boundAddr.sin_port)

        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            while let self, !self.isStopped {
                let clientFd = Darwin.accept(fd, nil, nil)
                if clientFd < 0 { break }
                var noSigPipe: Int32 = 1
                _ = setsockopt(clientFd, SOL_SOCKET, SO_NOSIGPIPE, &noSigPipe, socklen_t(MemoryLayout<Int32>.size))
                DispatchQueue.global(qos: .userInitiated).async { [weak self] in
                    self?.handleConnection(clientFd)
                }
            }
        }
    }

    private var isStopped: Bool { lock.withLock { stopped } }

    private func handleConnection(_ clientFd: Int32) {
        defer { Darwin.close(clientFd) }
        var buf = [UInt8](repeating: 0, count: 4096)
        let n = Darwin.recv(clientFd, &buf, buf.count, 0)
        guard n > 0, let request = String(bytes: buf[0..<n], encoding: .utf8) else { return }
        let firstLine = request.split(separator: "\r\n", maxSplits: 1).first ?? ""
        let parts = firstLine.split(separator: " ")
        let target = parts.count >= 2 ? String(parts[1]) : "/"
        let components = URLComponents(string: "http://127.0.0.1\(target)")
        let path = components?.path ?? target

        let jsonBody: String
        switch path {
        case "/api/v1/status":
            jsonBody = #"{"now":2000,"repos":[{"name":"drover-ui","paused":false}]}"#
        case "/api/v1/stats":
            jsonBody = #"{"merged_7d":1,"queued":0}"#
        case "/api/v1/queue":
            jsonBody = #"{"items":[],"recent_done":[],"done_hours":24}"#
        case "/api/v1/lanes", "/api/v1/asks", "/api/v1/issues":
            jsonBody = "[]"
        case "/api/v1/jobs":
            jsonBody = #"{"jobs":[]}"#
        case "/api/v1/setup":
            jsonBody = #"{"repos":[]}"#
        case "/api/v1/events":
            let queryItems = components?.queryItems ?? []
            let beforeSeq = queryItems.first(where: { $0.name == "before_seq" })?.value.flatMap(Int64.init)
            let limit = queryItems.first(where: { $0.name == "limit" })?.value.flatMap(Int.init) ?? 50
            let seqs: [Int64]
            if let beforeSeq {
                lock.withLock { beforeSeqQueries.append(beforeSeq) }
                seqs = Array(archive.filter { $0 < beforeSeq }.prefix(limit))
            } else {
                let range: ClosedRange<Int64>? = lock.withLock {
                    guard !windows.isEmpty else { return nil }
                    let idx = min(windowIndex, windows.count - 1)
                    windowIndex += 1
                    return windows[idx]
                }
                seqs = range.map { Array($0.reversed()) } ?? []
            }
            let items = seqs.map { seq in
                #"{"seq":\#(seq),"ts":\#(2000 + seq),"repo":"drover-ui","issue":51,"kind":"checks","actor":"drover","data":{}}"#
            }
            jsonBody = "[" + items.joined(separator: ",") + "]"
        default:
            let body = #"{"error":"not found"}"#
            let resp =
                "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: \(body.utf8.count)\r\nConnection: close\r\n\r\n\(body)"
            sendAll(clientFd, Data(resp.utf8))
            return
        }

        let resp =
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \(jsonBody.utf8.count)\r\nConnection: close\r\n\r\n\(jsonBody)"
        sendAll(clientFd, Data(resp.utf8))
    }

    private func sendAll(_ fd: Int32, _ data: Data) {
        data.withUnsafeBytes { raw in
            guard let base = raw.baseAddress else { return }
            var sent = 0
            while sent < raw.count {
                let n = Darwin.send(fd, base.advanced(by: sent), raw.count - sent, 0)
                if n <= 0 { break }
                sent += n
            }
        }
    }

    func stop() {
        let shouldClose: Bool = lock.withLock {
            if stopped { return false }
            stopped = true
            return true
        }
        if shouldClose {
            Darwin.shutdown(serverFd, SHUT_RDWR)
            Darwin.close(serverFd)
        }
    }

    deinit {
        stop()
    }
}

@Test @MainActor func realFfiSlidingEventWindowsEnforceRetentionCapWithoutReintroducingEvictedEvents() async throws {
    let server = try SlidingEventsHttpServer(
        windows: [1...80, 41...120, 81...160, 121...200, 161...240],
        archiveRange: 1...240
    )
    defer { server.stop() }

    let client = try DroverFfiClient(
        config: FfiServerConfig(
            baseUrl: "http://127.0.0.1:\(server.port)",
            bearerToken: nil,
            retryMs: 50,
            timeoutSecs: 5,
            cachePath: nil
        )
    )
    let model = BoardModel(
        service: client,
        isDemoMode: false,
        credentials: MemoryCredentials(),
        preferencesStore: MemoryPreferences(),
        maxRetainedEvents: 100,
        maxPagedEvents: 100
    )
    defer { model.stop() }

    // Drive 4 overlapping sliding refreshes through the real Rust FFI reducer.
    for _ in 0..<4 {
        await model.refresh()
    }

    let expected100: [Int64] = Array((101...200).reversed())
    #expect(client.state().snapshot.events.map(\.seq) == expected100)
    #expect(model.snapshot.events.map(\.seq) == expected100)
    #expect(model.allEvents.map(\.seq) == expected100)

    // Paginating older starts cleanly at before_seq=101 and loads 51...100.
    await model.loadOlderEvents()
    #expect(server.recordedBeforeSeqs == [101])
    #expect(model.allEvents.map(\.seq) == Array((51...200).reversed()))

    // Defense-in-depth: even if Rust holds a wider window than Swift's cap,
    // `BoardModel.allEvents` must never reintroduce events evicted by Swift's retention trim.
    client.setMaxRetainedEvents(maxEvents: 5_000)
    await model.refresh()
    #expect(client.state().snapshot.events.map(\.seq) == Array((101...240).reversed()))
    #expect(model.allEvents.map(\.seq) == Array((141...240).reversed()) + Array((51...100).reversed()))
    #expect(!model.allEvents.contains(where: { $0.seq >= 101 && $0.seq <= 140 }))

    // Pagination after trim resumes from the trimmed live floor (141) to recover 91...140 without skipping.
    await model.loadOlderEvents()
    #expect(server.recordedBeforeSeqs == [101, 141])
    for seq in Int64(101)...Int64(140) {
        #expect(model.allEvents.contains(where: { $0.seq == seq }))
    }
}

@Test @MainActor func overlappingServerRewindAndEmptyHistoryResetBoardModelEvents() async throws {
    let archive = (1...120).reversed().map { makeEvent(seq: Int64($0)) }
    let initialWindow = (51...100).reversed().map { makeEvent(seq: Int64($0)) }
    let service = ControlledBoardService(
        url: "https://rewind.example",
        state: makeStateWithEvents(initialWindow),
        eventArchive: archive
    )
    let model = makeModel(service: service)
    await model.start()
    defer { model.stop() }

    // Page older history (1...50) so both liveRetainedEvents (51...100) and pagedEvents (1...50) are populated.
    await model.loadOlderEvents()
    #expect(model.allEvents.map(\.seq) == Array((1...100).reversed()))

    let listener = try #require(service.latestListener)

    // Overlapping rewind: server rewinds from 1...100 to 1...20.
    // Obsolete events 21...100 and pre-rewind paged history must be discarded.
    let rewoundWindow = (1...20).reversed().map { makeEvent(seq: Int64($0)) }
    listener.onState(state: makeStateWithEvents(rewoundWindow))
    for _ in 0..<40 where model.snapshot.events.first?.seq != 20 {
        await Task.yield()
    }
    #expect(model.allEvents.map(\.seq) == Array((1...20).reversed()))

    // Partial overlapping rewind: grow to 10...60, then rewind to 1...30; obsolete 31...60 must disappear.
    let expandedWindow = (10...60).reversed().map { makeEvent(seq: Int64($0)) }
    listener.onState(state: makeStateWithEvents(expandedWindow))
    for _ in 0..<40 where model.snapshot.events.first?.seq != 60 {
        await Task.yield()
    }
    #expect(model.allEvents.map(\.seq) == Array((1...60).reversed()))

    let partialRewind = (1...30).reversed().map { makeEvent(seq: Int64($0)) }
    listener.onState(state: makeStateWithEvents(partialRewind))
    for _ in 0..<40 where model.snapshot.events.first?.seq != 30 {
        await Task.yield()
    }
    #expect(model.allEvents.map(\.seq) == Array((1...30).reversed()))

    // Empty history reset: server returns [] after history wipe.
    listener.onState(state: makeStateWithEvents([]))
    for _ in 0..<40 where !model.snapshot.events.isEmpty {
        await Task.yield()
    }
    #expect(model.allEvents.isEmpty)

    // New events after empty reset populate cleanly with no pre-reset ghosts.
    let freshAfterClear = (1...5).reversed().map { makeEvent(seq: Int64($0)) }
    listener.onState(state: makeStateWithEvents(freshAfterClear))
    for _ in 0..<40 where model.snapshot.events.first?.seq != 5 {
        await Task.yield()
    }
    #expect(model.allEvents.map(\.seq) == [5, 4, 3, 2, 1])
}

@Test @MainActor func realFfiOverlappingRewindAndEmptyHistoryResetBothRustAndSwiftState() async throws {
    let server = try SlidingEventsHttpServer(
        windows: [1...100, 1...20, nil, 1...5],
        archiveRange: 1...100
    )
    defer { server.stop() }

    let client = try DroverFfiClient(
        config: FfiServerConfig(
            baseUrl: "http://127.0.0.1:\(server.port)",
            bearerToken: nil,
            retryMs: 50,
            timeoutSecs: 5,
            cachePath: nil
        )
    )
    let model = BoardModel(
        service: client,
        isDemoMode: false,
        credentials: MemoryCredentials(),
        preferencesStore: MemoryPreferences(),
        maxRetainedEvents: 200,
        maxPagedEvents: 200
    )
    defer { model.stop() }

    // 1. Initial live window 1...100.
    await model.refresh()
    #expect(client.state().snapshot.events.map(\.seq) == Array((1...100).reversed()))
    #expect(model.allEvents.map(\.seq) == Array((1...100).reversed()))

    // 2. Overlapping rewind 1...100 -> 1...20 must discard obsolete 21...100 in both Rust and Swift.
    await model.refresh()
    #expect(client.state().snapshot.events.map(\.seq) == Array((1...20).reversed()))
    #expect(model.allEvents.map(\.seq) == Array((1...20).reversed()))

    // 3. Empty history reset -> [] clears both Rust and Swift state.
    await model.refresh()
    #expect(client.state().snapshot.events.isEmpty)
    #expect(model.allEvents.isEmpty)

    // 4. Subsequent fresh events 1...5 resume cleanly.
    await model.refresh()
    #expect(client.state().snapshot.events.map(\.seq) == [5, 4, 3, 2, 1])
    #expect(model.allEvents.map(\.seq) == [5, 4, 3, 2, 1])
}

@Test @MainActor func boardModelEventHistoryResetClearsNotificationDeduplicationAndBoundsRetention() async throws {
    let dispatcher = RecordingNotificationDispatcher(status: .authorized)
    let coordinator = NotificationCoordinator(dispatcher: dispatcher)
    var prefs = UserPreferences()
    prefs.alerts = AlertSettings(enabled: true, ownerAsks: true, rateLimits: true, merges: true, checkFailures: true)

    func makeMergedEvent(_ seq: Int64, issue: UInt64) -> FfiEventRecord {
        FfiEventRecord(
            seq: seq,
            ts: FixtureData.now + seq,
            repo: "drover-ui",
            issue: issue,
            kind: "merged",
            actor: "drover",
            dataJson: #"{"summary":"Merged \#(issue)"}"#
        )
    }

    let initialWindow = (1...10).reversed().map { makeMergedEvent(Int64($0), issue: UInt64($0)) }
    let service = ControlledBoardService(
        url: "https://rewind-alerts.example",
        state: makeStateWithEvents(initialWindow)
    )
    let model = BoardModel(
        service: service,
        isDemoMode: false,
        credentials: MemoryCredentials(),
        preferencesStore: MemoryPreferences(initial: prefs),
        notifications: coordinator,
        maxRetainedEvents: 4,
        maxPagedEvents: 10
    )
    await model.start()
    defer { model.stop() }

    #expect(dispatcher.delivered().isEmpty)
    #expect(coordinator.maxSeenEventSeqs == 4)
    #expect(coordinator.seenEventSeqCount == 4)

    let listener = try #require(service.latestListener)

    // Rewind from 1...10 to 1...2: reused seqs must alert again and retention stays bounded.
    listener.onState(state: makeStateWithEvents([makeMergedEvent(2, issue: 202), makeMergedEvent(1, issue: 201)]))
    for _ in 0..<40 where dispatcher.delivered().count < 2 {
        await Task.yield()
    }
    #expect(dispatcher.delivered().map(\.id) == ["drover-ev-2", "drover-ev-1"])
    #expect(coordinator.seenEventSeqCount == 2)

    // Clear history to empty, then deliver a new event reusing seq 2.
    listener.onState(state: makeStateWithEvents([]))
    for _ in 0..<40 where !model.allEvents.isEmpty {
        await Task.yield()
    }
    #expect(coordinator.seenEventSeqCount == 0)

    listener.onState(state: makeStateWithEvents([makeMergedEvent(2, issue: 302)]))
    for _ in 0..<40 where dispatcher.delivered().count < 3 {
        await Task.yield()
    }
    #expect(dispatcher.delivered().map(\.id) == ["drover-ev-2", "drover-ev-1", "drover-ev-2"])
}

// MARK: - Review Findings Regression Tests

/// Notification dispatcher that can suspend `deliver(...)` on a specific notification ID via `AsyncGate`.
private final class GatedNotificationDispatcher: NotificationDispatcher, @unchecked Sendable {
    private let lock = NSLock()
    private let gate: AsyncGate
    private let gatedID: String
    private var deliveredIDs: [String] = []

    init(gatedID: String, gate: AsyncGate) {
        self.gatedID = gatedID
        self.gate = gate
    }

    func authorizationStatus() async -> NotificationPermission { .authorized }
    func requestAuthorization() async throws -> Bool { true }

    func deliver(id: String, title: String, subtitle: String?, body: String) async {
        if id == gatedID {
            await gate.enterAndWait()
        }
        lock.withLock { deliveredIDs.append(id) }
    }

    func delivered() -> [String] { lock.withLock { deliveredIDs } }
}

/// Loopback HTTP + silent keepalive-only SSE server for testing failed initial startup recovery.
private final class KeepaliveSseLoopbackServer: @unchecked Sendable {
    private let serverFd: Int32
    let port: UInt16
    private let lock = NSLock()
    private var stopped = false
    private var statusFailuresRemaining: Int
    private var sseConnections = 0
    private var activeClientFds: [Int32] = []

    var sseConnectionCount: Int { lock.withLock { sseConnections } }

    func setStatusFailures(_ count: Int) {
        lock.withLock { statusFailuresRemaining = count }
    }

    init(initialStatusFailures: Int) throws {
        self.statusFailuresRemaining = initialStatusFailures

        let fd = Darwin.socket(AF_INET, SOCK_STREAM, 0)
        guard fd >= 0 else { throw POSIXError(.EIO) }
        var yes: Int32 = 1
        _ = setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &yes, socklen_t(MemoryLayout<Int32>.size))

        var addr = sockaddr_in()
        addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = 0
        addr.sin_addr = in_addr(s_addr: inet_addr("127.0.0.1"))

        let bound = withUnsafePointer(to: &addr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sockPtr in
                Darwin.bind(fd, sockPtr, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        guard bound == 0, Darwin.listen(fd, 16) == 0 else {
            Darwin.close(fd)
            throw POSIXError(.EADDRINUSE)
        }

        var boundAddr = sockaddr_in()
        var addrLen = socklen_t(MemoryLayout<sockaddr_in>.size)
        _ = withUnsafeMutablePointer(to: &boundAddr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sockPtr in
                Darwin.getsockname(fd, sockPtr, &addrLen)
            }
        }
        self.serverFd = fd
        self.port = UInt16(bigEndian: boundAddr.sin_port)

        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            while let self, !self.isStopped {
                let clientFd = Darwin.accept(fd, nil, nil)
                if clientFd < 0 { break }
                DispatchQueue.global(qos: .userInitiated).async { [weak self] in
                    self?.handleConnection(clientFd)
                }
            }
        }
    }

    private var isStopped: Bool { lock.withLock { stopped } }

    private func handleConnection(_ clientFd: Int32) {
        var buf = [UInt8](repeating: 0, count: 4096)
        let n = Darwin.recv(clientFd, &buf, buf.count, 0)
        guard n > 0 else {
            Darwin.close(clientFd)
            return
        }
        let req = String(decoding: buf.prefix(n), as: UTF8.self)
        let firstLine = req.split(separator: "\r\n", maxSplits: 1).first.map(String.init) ?? ""
        let target = firstLine.split(separator: " ").dropFirst().first.map(String.init) ?? "/"
        let path = target.split(separator: "?", maxSplits: 1).first.map(String.init) ?? "/"

        if path == "/api/v1/stream" {
            let keepOpen: Bool = lock.withLock {
                if stopped { return false }
                sseConnections += 1
                activeClientFds.append(clientFd)
                return true
            }
            guard keepOpen else {
                Darwin.close(clientFd)
                return
            }
            let headers =
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\n\r\n: keepalive\n\n"
            sendAll(clientFd, Data(headers.utf8))
            // Keep the silent keepalive-only stream open until stopped or client closes.
            var drain = [UInt8](repeating: 0, count: 64)
            while !isStopped {
                let readBytes = Darwin.recv(clientFd, &drain, drain.count, 0)
                if readBytes <= 0 { break }
            }
            lock.withLock {
                activeClientFds.removeAll { $0 == clientFd }
            }
            Darwin.close(clientFd)
            return
        }

        let (statusLine, body) = response(forPath: path)
        let payload =
            "HTTP/1.1 \(statusLine)\r\nContent-Type: application/json\r\nContent-Length: \(body.utf8.count)\r\nConnection: close\r\n\r\n\(body)"
        sendAll(clientFd, Data(payload.utf8))
        Darwin.close(clientFd)
    }

    private func sendAll(_ fd: Int32, _ data: Data) {
        data.withUnsafeBytes { raw in
            guard let base = raw.baseAddress else { return }
            var sent = 0
            while sent < raw.count {
                let wrote = Darwin.send(fd, base.advanced(by: sent), raw.count - sent, 0)
                if wrote <= 0 { break }
                sent += wrote
            }
        }
    }

    private func response(forPath path: String) -> (String, String) {
        switch path {
        case "/api/v1/status":
            let shouldFail: Bool = lock.withLock {
                if statusFailuresRemaining > 0 {
                    statusFailuresRemaining -= 1
                    return true
                }
                return false
            }
            if shouldFail {
                return ("503 Service Unavailable", #"{"error":"booting"}"#)
            }
            return ("200 OK", #"{"now":1797753600,"repos":[{"name":"drover-ui","paused":false}]}"#)
        case "/api/v1/stats":
            return ("200 OK", #"{"merged_7d":3,"queued":1}"#)
        case "/api/v1/queue":
            return (
                "200 OK",
                #"{"items":[{"repo":"drover-ui","issue":51,"position":0,"stage":"queued","title":"Recovered issue"}],"recent_done":[],"done_hours":24}"#
            )
        case "/api/v1/lanes", "/api/v1/asks", "/api/v1/events", "/api/v1/issues", "/api/v1/jobs":
            return ("200 OK", "[]")
        case "/api/v1/setup":
            return ("200 OK", #"{"repos":[]}"#)
        default:
            return ("404 Not Found", #"{"error":"not found"}"#)
        }
    }

    func stop() {
        let (shouldClose, fds): (Bool, [Int32]) = lock.withLock {
            if stopped { return (false, []) }
            stopped = true
            let open = activeClientFds
            activeClientFds.removeAll()
            return (true, open)
        }
        guard shouldClose else { return }
        Darwin.shutdown(serverFd, SHUT_RDWR)
        Darwin.close(serverFd)
        for clientFd in fds {
            Darwin.shutdown(clientFd, SHUT_RDWR)
        }
    }

    deinit {
        stop()
    }
}

@Test @MainActor func failedInitialRefreshSchedulesReconnectWithoutSubscribingAndStopsOnTerminalError() async throws {
    // 1. Transient startup refresh error must NOT immediately open a subscription; it marks state stale/disconnected
    //    and schedules a reconnect retry that populates the board and subscribes once recovery succeeds.
    let clock = TestReconnectClock()
    let service = ControlledBoardService(url: "https://startup-retry.example", state: .empty)
    let calls = LockedCounter()
    service.setRefreshHandler { _, _ in
        if calls.next() == 1 {
            throw FfiError.Http(status: 503, message: "daemon booting")
        }
        return makeDoneWindowState(doneHours: 24, doneIssues: [501])
    }

    let model = BoardModel(
        service: service,
        isDemoMode: false,
        credentials: MemoryCredentials(),
        preferencesStore: MemoryPreferences(),
        reconnectBaseDelay: .seconds(2),
        reconnectSleep: { try await clock.sleep($0) }
    )
    defer { model.stop() }

    await model.start()
    #expect(service.subscribeCount == 0)
    #expect(model.boardState.connection == .disconnected)
    #expect(model.boardState.stale)
    #expect(model.toast?.tone == .bad)

    let retryDelay = await clock.waitForScheduledDelay()
    #expect(retryDelay == .seconds(2))
    clock.advance()

    for _ in 0..<80 where service.subscribeCount < 1 {
        await Task.yield()
    }
    #expect(service.subscribeCount == 1)
    #expect(!model.boardState.stale)
    #expect(model.snapshot.recentDone.map(\.issue) == [501])

    // 2. Terminal 401 on initial refresh must NOT subscribe or schedule auto-reconnect.
    let authClock = TestReconnectClock()
    let authService = ControlledBoardService(url: "https://startup-401.example", state: .empty)
    authService.setRefreshHandler { _, _ in
        throw FfiError.Http(status: 401, message: "unauthorized")
    }
    let authModel = BoardModel(
        service: authService,
        isDemoMode: false,
        credentials: MemoryCredentials(),
        preferencesStore: MemoryPreferences(),
        reconnectBaseDelay: .seconds(2),
        reconnectSleep: { try await authClock.sleep($0) }
    )
    defer { authModel.stop() }

    await authModel.start()
    #expect(authService.subscribeCount == 0)
    #expect(!authClock.hasPendingSleep)
    #expect(authModel.boardState.connection == .disconnected)
    #expect(authModel.boardState.stale)
}

@Test @MainActor func realFfiFailedStartupFollowedBySilentKeepaliveSsePopulatesBoard() async throws {
    let server = try KeepaliveSseLoopbackServer(initialStatusFailures: 1)
    defer { server.stop() }

    // 1. Direct FFI layer: failed initial refresh followed by a silent keepalive-only SSE connection
    //    must trigger a snapshot refresh on Connecting -> Live instead of staying empty indefinitely.
    let directClient = try DroverFfiClient(
        config: FfiServerConfig(
            baseUrl: "http://127.0.0.1:\(server.port)",
            bearerToken: nil,
            retryMs: 50,
            timeoutSecs: 5,
            cachePath: nil
        )
    )
    await #expect(throws: FfiError.self) {
        _ = try await directClient.refresh(doneHours: 24, eventsLimit: 50)
    }
    #expect(directClient.state().snapshot.queue.isEmpty)

    let ear = Ear()
    let sub = try directClient.subscribe(doneHours: 24, eventsLimit: 50, listener: ear) as Subscription
    defer { sub.cancel() }

    let directTimeout = DispatchWorkItem { sub.cancel() }
    DispatchQueue.global().asyncAfter(deadline: .now() + .seconds(5), execute: directTimeout)
    defer { directTimeout.cancel() }

    for await update in ear.stream {
        if case .state(let st) = update, st.connection == .live && !st.stale && st.snapshot.queue.count == 1 {
            break
        }
    }
    directTimeout.cancel()
    let directState = directClient.state()
    #expect(directState.connection == .live)
    #expect(!directState.stale)
    #expect(directState.snapshot.queue.map(\.issue) == [51])
    #expect(directState.revision > 0)
    sub.cancel()

    // 2. Full BoardModel.start() flow: failed initial refresh recovers cleanly and goes live
    //    against a silent keepalive-only SSE stream without leaving the board empty.
    server.setStatusFailures(1)
    let reconnectClock = TestReconnectClock()
    let modelClient = try DroverFfiClient(
        config: FfiServerConfig(
            baseUrl: "http://127.0.0.1:\(server.port)",
            bearerToken: nil,
            retryMs: 50,
            timeoutSecs: 5,
            cachePath: nil
        )
    )
    let model = BoardModel(
        service: modelClient,
        isDemoMode: false,
        credentials: MemoryCredentials(),
        preferencesStore: MemoryPreferences(),
        reconnectBaseDelay: .milliseconds(20),
        reconnectSleep: { try await reconnectClock.sleep($0) }
    )
    defer { model.stop() }

    await model.start()
    #expect(model.snapshot.queue.isEmpty)
    #expect(model.boardState.stale)

    _ = await reconnectClock.waitForScheduledDelay()
    reconnectClock.advance()

    let modelDeadline = ContinuousClock.now + .seconds(5)
    while ContinuousClock.now < modelDeadline {
        if model.boardState.connection == .live && !model.boardState.stale && model.snapshot.queue.count == 1 {
            break
        }
        await Task.yield()
    }
    #expect(model.boardState.connection == .live)
    #expect(!model.boardState.stale)
    #expect(model.snapshot.queue.map(\.issue) == [51])
    #expect(model.repos.map(\.name) == ["drover-ui"])
    #expect(server.sseConnectionCount >= 2)
}

@Test @MainActor func bufferedSseStateDoesNotOverwriteNewerManualRefreshWhileListenerSuspends() async throws {
    let gate = AsyncGate()
    let dispatcher = GatedNotificationDispatcher(gatedID: "drover-ev-501", gate: gate)
    let coordinator = NotificationCoordinator(dispatcher: dispatcher)
    var prefs = UserPreferences()
    prefs.alerts = AlertSettings(enabled: true, ownerAsks: true, rateLimits: true, merges: true, checkFailures: true)

    func makeMergedEvent(_ seq: Int64, issue: UInt64) -> FfiEventRecord {
        FfiEventRecord(
            seq: seq,
            ts: FixtureData.now + seq,
            repo: "drover-ui",
            issue: issue,
            kind: "merged",
            actor: "drover",
            dataJson: #"{"summary":"Merged \#(issue)"}"#
        )
    }

    func makeSnapshotState(revision: UInt64, doneIssues: [UInt64], events: [FfiEventRecord]) -> FfiBoardState {
        let base = FixtureData.initialState.snapshot
        let done = doneIssues.map { num in
            FfiRecentDone(
                repo: "drover-ui",
                issue: num,
                title: "Done #\(num)",
                prNumber: num + 100,
                mergeSha: "sha\(num)",
                mergedAt: FixtureData.now - 60
            )
        }
        return FfiBoardState(
            revision: revision,
            connection: .live,
            snapshot: FfiBoardSnapshot(
                fetchedAt: FixtureData.now + Int64(revision),
                status: base.status,
                stats: base.stats,
                queue: base.queue,
                recentDone: done,
                doneHours: 24,
                lanes: base.lanes,
                asks: base.asks,
                events: events,
                issues: base.issues,
                setup: base.setup,
                jobs: base.jobs
            ),
            stale: false,
            refreshNeeded: false,
            lastError: nil,
            sseReconnects: 0,
            lastEventId: "ev-rev-\(revision)"
        )
    }

    let initialState = makeSnapshotState(revision: 10, doneIssues: [10], events: [makeMergedEvent(500, issue: 10)])
    let service = ControlledBoardService(url: "https://revision-race.example", state: initialState)
    service.setRefreshHandler { _, _ in initialState }
    let model = BoardModel(
        service: service,
        isDemoMode: false,
        credentials: MemoryCredentials(),
        preferencesStore: MemoryPreferences(initial: prefs),
        notifications: coordinator
    )
    await model.start()
    defer { model.stop() }
    #expect(model.boardState.revision == 10)

    let listener = try #require(service.latestListener)

    // 1. SSE delivers rev 11 with a new merged event (seq 501); handleStreamUpdate suspends inside notification delivery.
    let sseState11 = makeSnapshotState(
        revision: 11,
        doneIssues: [11],
        events: [makeMergedEvent(501, issue: 11), makeMergedEvent(500, issue: 10)]
    )
    listener.onState(state: sseState11)
    await gate.waitUntilEntered()
    #expect(model.boardState.revision == 11)

    // 2. While suspended, SSE buffers an older state (rev 12) in Ear's AsyncStream before manual refresh commits rev 13.
    let staleBufferedSse12 = makeSnapshotState(
        revision: 12,
        doneIssues: [401],
        events: [makeMergedEvent(502, issue: 401), makeMergedEvent(501, issue: 11), makeMergedEvent(500, issue: 10)]
    )
    listener.onState(state: staleBufferedSse12)

    let newerManual13 = makeSnapshotState(
        revision: 13,
        doneIssues: [999],
        events: [makeMergedEvent(503, issue: 999), makeMergedEvent(501, issue: 11), makeMergedEvent(500, issue: 10)]
    )
    service.setRefreshHandler { _, _ in newerManual13 }
    await model.refresh()

    #expect(model.boardState.revision == 13)
    #expect(model.snapshot.recentDone.map(\.issue) == [999])
    #expect(dispatcher.delivered().contains("drover-ev-503"))

    // 3. Release notification delivery so the listener dequeues buffered rev 12.
    //    Rev 12 must be rejected: neither overwriting rev 13 nor firing notifications for seq 502.
    gate.release()
    for _ in 0..<40 {
        await Task.yield()
    }
    #expect(model.boardState.revision == 13)
    #expect(model.snapshot.recentDone.map(\.issue) == [999])
    #expect(!dispatcher.delivered().contains("drover-ev-502"))

    // 4. Subsequent higher-revision SSE state (rev 14) IS applied after rev 12 was drained from the FIFO stream.
    let newerSse14 = makeSnapshotState(
        revision: 14,
        doneIssues: [1004],
        events: [makeMergedEvent(504, issue: 1004), makeMergedEvent(503, issue: 999), makeMergedEvent(501, issue: 11)]
    )
    listener.onState(state: newerSse14)
    let deadline = ContinuousClock.now + .seconds(5)
    while ContinuousClock.now < deadline &&
        (model.boardState.revision < 14 || !dispatcher.delivered().contains("drover-ev-504")) {
        await Task.yield()
    }
    #expect(model.boardState.revision == 14)
    #expect(model.snapshot.recentDone.map(\.issue) == [1004])
    #expect(dispatcher.delivered().contains("drover-ev-501"))
    #expect(dispatcher.delivered().contains("drover-ev-503"))
    #expect(dispatcher.delivered().contains("drover-ev-504"))
    #expect(!dispatcher.delivered().contains("drover-ev-502"))
}

@Test func serverKeychainUpdatesInPlacePreservesExistingEntryOnFailureAndPropagatesErrors() throws {
    final class FakeKeychainBackend: @unchecked Sendable {
        private let lock = NSLock()
        var storedData: Data?
        var operationsLog: [String] = []
        var forcedUpdateStatus: OSStatus?
        var forcedAddStatus: OSStatus?
        var forcedDeleteStatus: OSStatus?
        var simulateDuplicateOnce = false

        var ops: KeychainOperations {
            KeychainOperations(
                copyMatching: { _, result in
                    self.lock.withLock {
                        self.operationsLog.append("copy")
                        guard let data = self.storedData else { return errSecItemNotFound }
                        result?.pointee = data as CFData
                        return errSecSuccess
                    }
                },
                add: { item in
                    self.lock.withLock {
                        self.operationsLog.append("add")
                        if self.simulateDuplicateOnce {
                            self.simulateDuplicateOnce = false
                            self.storedData = Data("existing".utf8)
                            return errSecDuplicateItem
                        }
                        if let forced = self.forcedAddStatus { return forced }
                        if self.storedData != nil { return errSecDuplicateItem }
                        let dict = item as NSDictionary
                        self.storedData = dict[kSecValueData] as? Data
                        return errSecSuccess
                    }
                },
                update: { _, attributes in
                    self.lock.withLock {
                        self.operationsLog.append("update")
                        if let forced = self.forcedUpdateStatus { return forced }
                        guard self.storedData != nil else { return errSecItemNotFound }
                        let dict = attributes as NSDictionary
                        self.storedData = dict[kSecValueData] as? Data
                        return errSecSuccess
                    }
                },
                delete: { _ in
                    self.lock.withLock {
                        self.operationsLog.append("delete")
                        if let forced = self.forcedDeleteStatus { return forced }
                        guard self.storedData != nil else { return errSecItemNotFound }
                        self.storedData = nil
                        return errSecSuccess
                    }
                }
            )
        }
    }

    let backend = FakeKeychainBackend()
    let keychain = ServerKeychain(service: "dev.drover.test", account: "server", operations: backend.ops)

    // 1. Initial save on empty Keychain tries update (not found) then adds, without calling delete.
    let first = StoredServer(url: "https://one.example", token: "tok-1")
    try keychain.save(first)
    #expect(keychain.load() == first)
    #expect(backend.operationsLog == ["update", "add", "copy"])

    // 2. Replacing existing credentials updates in place without deleting or adding.
    backend.operationsLog.removeAll()
    let second = StoredServer(url: "https://two.example", token: "tok-2")
    try keychain.save(second)
    #expect(keychain.load() == second)
    #expect(backend.operationsLog == ["update", "copy"])

    // 3. Failed update throws and preserves the prior entry intact (never deletes first).
    backend.operationsLog.removeAll()
    backend.forcedUpdateStatus = errSecInteractionNotAllowed
    let third = StoredServer(url: "https://three.example", token: "tok-3")
    #expect(throws: CredentialStoreError.keychainFailure(operation: "update", status: errSecInteractionNotAllowed)) {
        try keychain.save(third)
    }
    backend.forcedUpdateStatus = nil
    #expect(!backend.operationsLog.contains("delete"))
    #expect(keychain.load() == second)

    // 4. Concurrent add race (update -> errSecItemNotFound, add -> errSecDuplicateItem) retries update in place.
    try keychain.clear()
    backend.operationsLog.removeAll()
    backend.simulateDuplicateOnce = true
    try keychain.save(third)
    #expect(backend.operationsLog == ["update", "add", "update"])
    #expect(keychain.load() == third)

    // 5. clear() succeeds when missing (errSecItemNotFound) and propagates unexpected errors.
    try keychain.clear()
    try keychain.clear()
    backend.forcedDeleteStatus = errSecAuthFailed
    #expect(throws: CredentialStoreError.keychainFailure(operation: "delete", status: errSecAuthFailed)) {
        try keychain.clear()
    }
}

@Test @MainActor func connectPropagatesCredentialSaveFailureWithoutReplacingConnectionOrCache() async throws {
    let tempDir = FileManager.default.temporaryDirectory
        .appendingPathComponent("drover-keychain-fail-\(UUID().uuidString)", isDirectory: true)
    try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: tempDir) }
    let cacheFile = tempDir.appendingPathComponent("snapshot.json")
    try Data(#"{"cached":true}"#.utf8).write(to: cacheFile)

    let initialCreds = StoredServer(url: "https://server-a.example", token: "tok-a")
    let creds = MemoryCredentials(initial: initialCreds)
    let serviceA = ControlledBoardService(url: "https://server-a.example")
    let serviceB = ControlledBoardService(url: "https://server-b.example")

    let model = BoardModel(
        service: serviceA,
        isDemoMode: false,
        credentials: creds,
        preferencesStore: MemoryPreferences(),
        cachePath: cacheFile.path,
        serviceFactory: { _ in serviceB }
    )
    await model.start()
    defer { model.stop() }
    #expect(model.serverURL == "https://server-a.example")

    let expectedError = CredentialStoreError.keychainFailure(
        operation: "update",
        status: errSecInteractionNotAllowed
    )
    creds.setSaveError(expectedError)

    await #expect(throws: expectedError) {
        try await model.connect(url: "https://server-b.example", token: "tok-b")
    }

    // Prior connection, saved credentials, and offline cache must all remain intact.
    #expect(creds.load() == initialCreds)
    #expect(model.serverURL == "https://server-a.example")
    #expect(serviceA.clearCacheCount == 0)
    #expect(serviceB.subscribeCount == 0)
    #expect(FileManager.default.fileExists(atPath: cacheFile.path))
    #expect(model.toast?.text.contains("Connected") != true)

    // Disconnect still clears session state even if Keychain deletion fails, and surfaces a bad toast.
    creds.setClearError(CredentialStoreError.keychainFailure(operation: "delete", status: errSecAuthFailed))
    model.disconnect()
    #expect(model.service == nil)
    #expect(model.showServerSetup)
    #expect(model.toast?.tone == .bad)
    #expect(model.toast?.text.contains("clear saved credentials") == true)
}

private final class PaginationGate: @unchecked Sendable {
    private let lock = NSLock()
    private var entered = false
    private var released = false
    private var enteredCont: CheckedContinuation<Void, Never>?
    private var releaseCont: CheckedContinuation<Void, Never>?

    func enterAndWait() async {
        await withCheckedContinuation { cont in
            let (notifyEntered, alreadyReleased): (CheckedContinuation<Void, Never>?, Bool) = lock.withLock {
                entered = true
                let pending = enteredCont
                enteredCont = nil
                if released {
                    return (pending, true)
                }
                releaseCont = cont
                return (pending, false)
            }
            notifyEntered?.resume()
            if alreadyReleased { cont.resume() }
        }
    }

    func waitUntilEntered() async {
        await withCheckedContinuation { cont in
            let alreadyEntered: Bool = lock.withLock {
                if entered { return true }
                enteredCont = cont
                return false
            }
            if alreadyEntered { cont.resume() }
        }
    }

    func release() {
        let pending: CheckedContinuation<Void, Never>? = lock.withLock {
            released = true
            let cont = releaseCont
            releaseCont = nil
            return cont
        }
        pending?.resume()
    }
}

@Test @MainActor func oldServerPaginationCompletionNeverCorruptsReplacementSessionBookkeeping() async throws {
    // Exercise both orderings of stale Server A pagination cleanup relative to Server B's live retention trim:
    // (1) Server B trims first, then Server A finishes -> must NOT clear Server B's `lostCoverage` flag.
    // (2) Server A finishes first, then Server B trims -> must NOT clear Server B's active filter before trim.
    for releaseOldBeforeNewTrim in [false, true] {
        let initialWindow = (91...100).reversed().map { makeEvent(seq: Int64($0)) }
        let archiveA = (1...100).reversed().map { makeEvent(seq: Int64($0)) }
        let archiveB = (1...110).reversed().map { makeEvent(seq: Int64($0)) }
        let pageB = (41...90).reversed().map { makeEvent(seq: Int64($0)) }

        let serviceA = ControlledBoardService(
            url: "https://server-a.example",
            state: makeStateWithEvents(initialWindow),
            eventArchive: archiveA
        )
        let serviceB = ControlledBoardService(
            url: "https://server-b.example",
            state: makeStateWithEvents(initialWindow),
            eventArchive: archiveB
        )
        let gateA = PaginationGate()
        let gateB = PaginationGate()
        serviceA.setEventsHandler { _, _, _, _ in
            await gateA.enterAndWait()
            return [makeEvent(seq: 1)]
        }
        serviceB.setEventsHandler { _, _, _, _ in
            await gateB.enterAndWait()
            return pageB
        }

        let model = BoardModel(
            service: serviceA,
            isDemoMode: false,
            credentials: MemoryCredentials(),
            preferencesStore: MemoryPreferences(),
            maxRetainedEvents: 10,
            maxPagedEvents: 60,
            serviceFactory: { _ in serviceB }
        )
        await model.start()
        defer { model.stop() }

        // 1. Start pagination on Server A and suspend it mid-flight.
        let oldTask = Task { await model.loadOlderEvents() }
        await gateA.waitUntilEntered()

        // 2. Replace Server A with Server B while Server A's pagination request is still suspended.
        try await model.connect(url: "https://server-b.example", token: nil)
        #expect(model.serverURL == "https://server-b.example")
        #expect(!model.isLoadingOlderEvents)

        // 3. Start pagination on Server B and suspend it mid-flight.
        let newTask = Task { await model.loadOlderEvents() }
        await gateB.waitUntilEntered()
        #expect(model.isLoadingOlderEvents)

        let listenerB = try #require(serviceB.latestListener)
        let pushLiveTrimOnB: @MainActor () async -> Void = {
            // Sliding from 91...100 to 96...105 exceeds maxRetainedEvents (10) and evicts 91...95.
            let nextWindow = (96...105).reversed().map { makeEvent(seq: Int64($0)) }
            listenerB.onState(state: makeStateWithEvents(nextWindow))
            for _ in 0..<40 where model.snapshot.events.first?.seq != 105 {
                await Task.yield()
            }
        }

        if releaseOldBeforeNewTrim {
            // Release stale Server A pagination first; its defer must NOT wipe Server B's active filter or flag.
            gateA.release()
            await oldTask.value
            #expect(model.isLoadingOlderEvents)
            await pushLiveTrimOnB()
        } else {
            // Trigger Server B's live eviction first, then finish stale Server A pagination;
            // Server A's defer must NOT clear Server B's `lostCoverage` flag or `isLoadingOlderEvents`.
            await pushLiveTrimOnB()
            gateA.release()
            await oldTask.value
            #expect(model.isLoadingOlderEvents)
        }

        // 4. Now complete Server B's in-flight pagination; because coverage was lost during its flight,
        // it must NOT record cursor 41 and skip the evicted 91...95 window.
        gateB.release()
        await newTask.value
        #expect(!model.isLoadingOlderEvents)

        // 5. Next pagination on Server B must resume from the trimmed live floor (96), not skip to 41.
        serviceB.setEventsHandler(nil)
        await model.loadOlderEvents()
        #expect(serviceB.fetchedBeforeSeqs == [91, 96])
    }
}

private struct EventQuery: Equatable, Sendable {
    let repo: String?
    let limit: UInt32?
    let beforeSeq: Int64?
    let kinds: [String]
}

/// A log of `total` events with one merge every `mergedEvery`, served the way Drover pages it.
private final class PagedLog: @unchecked Sendable {
    private let lock = NSLock()
    private var queries: [EventQuery] = []
    private var failures = 0
    private let total: Int64
    private let mergedEvery: Int64

    init(total: Int64, mergedEvery: Int64) {
        self.total = total
        self.mergedEvery = mergedEvery
    }

    var seen: [EventQuery] { lock.withLock { queries } }
    func forget() { lock.withLock { queries = [] } }
    func failNext() { lock.withLock { failures = 1 } }

    func event(_ seq: Int64) -> FfiEventRecord {
        makeEvent(
            seq: seq, repo: seq % 4 == 0 ? "atlas" : "beta", kind: seq % mergedEvery == 0 ? "merged" : "update-failed"
        )
    }

    func page(_ query: EventQuery) throws -> [FfiEventRecord] {
        let fails = lock.withLock {
            queries.append(query)
            defer { failures = 0 }
            return failures > 0
        }
        if fails { throw FfiError.Http(status: 500, message: "synthetic failure") }
        var rows: [FfiEventRecord] = []
        var seq = min(total, (query.beforeSeq ?? .max) - 1)
        while seq > 0, rows.count < Int(min(query.limit ?? 50, 500)) {
            let kind = seq % mergedEvery == 0 ? "merged" : "update-failed"
            let repo = seq % 4 == 0 ? "atlas" : "beta"
            if query.kinds.isEmpty || query.kinds.contains(kind), query.repo == nil || query.repo == repo {
                rows.append(event(seq))
            }
            seq -= 1
        }
        return rows
    }

    @MainActor func board(live: Int64 = 80) async -> (BoardModel, ControlledBoardService) {
        let window = ((total - live + 1)...total).reversed().map(event)
        let service = ControlledBoardService(url: "https://log.example", state: makeStateWithEvents(window))
        service.setEventsHandler { [self] repo, limit, beforeSeq, kinds in
            try page(EventQuery(repo: repo, limit: limit, beforeSeq: beforeSeq, kinds: kinds))
        }
        let model = makeModel(service: service)
        model.selectedTab = .events
        model.repoFilter = .all
        await model.start()
        return (model, service)
    }
}

/// Loads by itself until the list is full or waits for the reader, as the Events tab does.
@MainActor private func settle(_ model: BoardModel) async {
    for _ in 0..<20 {
        let end = model.eventsEnd
        let shown = model.filteredEvents.count
        await model.loadOlderEventsIfNeeded(nearEnd: false)
        if model.eventsEnd == end, model.filteredEvents.count == shown { return }
    }
    Issue.record("the list never stopped loading by itself")
}

/// Waits for the observed state that `done` reads to make it true.
@MainActor private func until(_ done: @escaping @MainActor () -> Bool) async {
    while !done() {
        await withCheckedContinuation { (changed: CheckedContinuation<Void, Never>) in
            withObservationTracking {
                _ = done()
            } onChange: {
                changed.resume()
            }
        }
        await Task.yield()
    }
}

@Test(.timeLimit(.minutes(1))) @MainActor func pickingMergesAsksForThatKindAndFillsTheListWithoutATap() async {
    let log = PagedLog(total: 100_000, mergedEvery: 1_200)
    let (model, _) = await log.board()
    defer { model.stop() }
    // The hosted view, not the test, starts the load.
    let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 390, height: 700), styleMask: .borderless, backing: .buffered, defer: false
    )
    window.contentView = NSHostingView(rootView: EventsView(model: model).frame(width: 390, height: 700))
    window.layoutIfNeeded()
    model.selectedEventKind = "merges"
    #expect(model.eventsPending)
    await until { model.filteredEvents.count >= 50 && !model.isLoadingOlderEvents }
    #expect(model.filteredEvents.count >= 50)
    #expect(model.filteredEvents.allSatisfy { $0.kind == "merged" })
    #expect(log.seen.first?.kinds == ["merged"])
    #expect(log.seen.allSatisfy { $0.kinds == ["merged"] })
}

/// Every layer under `layer` that is taller than one screen.
@MainActor private func tallLayers(_ layer: CALayer?) -> [CALayer] {
    guard let layer else { return [] }
    return (layer.frame.height > 700 ? [layer] : []) + (layer.sublayers ?? []).flatMap(tallLayers)
}

@Test(.timeLimit(.minutes(1)), arguments: [SchemeID.cleanDark, .cleanLight])
@MainActor func theEventsCardGrowsWithItsRows(scheme: SchemeID) async throws {
    let log = PagedLog(total: 5_000, mergedEvery: 100)
    let (model, service) = await log.board(live: 8)
    defer { model.stop() }
    let older = PaginationGate()
    service.setEventsHandler { repo, limit, beforeSeq, kinds in
        await older.enterAndWait()
        return try log.page(EventQuery(repo: repo, limit: limit, beforeSeq: beforeSeq, kinds: kinds))
    }
    let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 390, height: 700), styleMask: .borderless, backing: .buffered, defer: false
    )
    window.isReleasedWhenClosed = false
    defer { window.close() }
    let host = NSHostingView(
        rootView: EventsView(model: model).environment(\.look, Look(scheme: scheme)).frame(width: 390, height: 700)
    )
    window.contentView = host
    func draw() {
        host.layoutSubtreeIfNeeded()
        window.displayIfNeeded()
    }
    draw()
    await older.waitUntilEntered()
    #expect(model.filteredEvents.count == 8)
    #expect(!tallLayers(host.layer).contains { $0 is CAGradientLayer })

    older.release()
    await until { model.filteredEvents.count >= 58 && !model.isLoadingOlderEvents }
    var tall: [CALayer] = []
    for _ in 0..<100 where !tall.contains(where: { $0 is CAGradientLayer }) {
        draw()
        tall = tallLayers(host.layer)
        await Task.yield()
    }
    // iOS draws no bitmap past 8192 pixels, so a card this tall has to be made of gradients, shapes and plain layers.
    let card = try #require(tall.compactMap { $0 as? CAGradientLayer }.first)
    #expect(card.frame.height * 3 > 8_192)
    let bitmaps = tall.filter { layer in
        !(layer is CAGradientLayer || layer is CAShapeLayer || layer.delegate is NSView)
            && (layer.contents != nil || type(of: layer) != CALayer.self)
    }
    #expect(bitmaps.isEmpty)
}

@Test @MainActor func allHasNoMissingEventsAfterLoadingMerges() async {
    let log = PagedLog(total: 5_000, mergedEvery: 100)
    let (model, _) = await log.board()
    defer { model.stop() }
    let live = model.filteredEvents.map(\.seq)
    model.selectedEventKind = "merges"
    await settle(model)
    #expect(model.filteredEvents.count >= 50)

    model.selectedEventKind = nil
    #expect(model.filteredEvents.map(\.seq) == live)
    log.forget()
    await model.loadOlderEvents()
    #expect(log.seen == [EventQuery(repo: nil, limit: 50, beforeSeq: live.last, kinds: [])])
    let seqs = model.filteredEvents.map(\.seq)
    #expect(seqs == Array(((5_000 - Int64(seqs.count) + 1)...5_000).reversed()))
    #expect(seqs.count == live.count + 50)
}

@Test @MainActor func changingTheFilterDuringALoadIgnoresTheOldResult() async {
    let log = PagedLog(total: 5_000, mergedEvery: 50)
    let (model, service) = await log.board()
    defer { model.stop() }
    let gate = PaginationGate()
    service.setEventsHandler { repo, limit, beforeSeq, kinds in
        if kinds.isEmpty { await gate.enterAndWait() }
        return try log.page(EventQuery(repo: repo, limit: limit, beforeSeq: beforeSeq, kinds: kinds))
    }
    model.selectedEventKind = "queue"
    let old = Task { await model.loadOlderEventsIfNeeded(nearEnd: false) }
    await gate.waitUntilEntered()
    #expect(model.isLoadingOlderEvents)

    model.selectedEventKind = "merges"
    #expect(!model.isLoadingOlderEvents)
    await model.loadOlderEventsIfNeeded(nearEnd: false)
    let merges = model.filteredEvents
    gate.release()
    await old.value
    #expect(!model.isLoadingOlderEvents)
    #expect(model.filteredEvents == merges)
    #expect(merges.count >= 50 && merges.allSatisfy { $0.kind == "merged" })
    #expect(log.seen.count { $0.kinds.isEmpty } == 1, "the old load must stop after its running page")
}

@Test @MainActor func thePageLimitSaysHowFarBackItLookedAndContinues() async throws {
    let log = PagedLog(total: 20_000, mergedEvery: 100_000)
    let (model, _) = await log.board()
    defer { model.stop() }
    model.selectedEventKind = "asks"
    await settle(model)
    #expect(model.filteredEvents.isEmpty)
    #expect(log.seen.count == 8)
    guard case .pageLimit(let reached) = model.eventsEnd else {
        Issue.record("expected the page limit, got \(model.eventsEnd)")
        return
    }
    let note = try #require(eventsNote(end: model.eventsEnd, now: reached + 7_200))
    #expect(note == "Searched back 2h. Older events may match.")
    #expect(model.toast?.text.contains("No older events") != true)
    #expect(eventsCanLoad(end: model.eventsEnd) && !model.eventsPending)

    log.forget()
    await model.loadOlderEvents()
    let resumed: Int64 = 20_000 - 80 - 3_200 + 1
    #expect(log.seen.first?.beforeSeq == resumed)
}

@Test @MainActor func repoAndSearchApplyToEveryPageAndAFailedLoadWaitsForARetry() async {
    let log = PagedLog(total: 8_000, mergedEvery: 8)
    let (model, _) = await log.board()
    defer { model.stop() }
    model.repoFilter = .one("atlas")
    model.selectedEventKind = "merges"
    model.searchText = "Absent"
    await settle(model)
    #expect(log.seen.count > 1)
    #expect(log.seen.allSatisfy { $0.repo == "atlas" && $0.kinds == ["merged"] })
    #expect(model.filteredEvents.isEmpty)

    model.searchText = ""
    log.failNext()
    await model.loadOlderEventsIfNeeded(nearEnd: false)
    #expect(model.eventsEnd == .failed)
    #expect(!model.isLoadingOlderEvents)
    let calls = log.seen.count
    await model.loadOlderEventsIfNeeded(nearEnd: true)
    #expect(log.seen.count == calls, "an error waits for the reader")
    await model.loadOlderEvents()
    #expect(model.eventsEnd == .more)
    #expect(model.filteredEvents.count >= 50)
}

@Test @MainActor func hiddenReposDoNotCountTowardsAFullList() async throws {
    let log = PagedLog(total: 5_000, mergedEvery: 100)
    let (model, service) = await log.board()
    defer { model.stop() }
    let live = model.filteredEvents
    #expect(live.count == 80)
    model.repoFilter = .active

    var next = service.currentState()
    next.revision = nextTestStateRevision()
    var status = try #require(next.snapshot.status)
    var atlas = try #require(status.repos.first)
    atlas.name = "atlas"
    atlas.paused = false
    var beta = atlas
    beta.name = "beta"
    beta.paused = true
    status.repos = [atlas, beta]
    next.snapshot.status = status
    next.snapshot.lanes = []
    let paused = next
    service.setRefreshHandler { _, _ in paused }
    await model.refresh()
    #expect(model.repoView.notice() != nil)
    #expect(model.filteredEvents.count == 20)
    await settle(model)
    #expect(model.filteredEvents.count >= 50)
    #expect(model.filteredEvents.allSatisfy { $0.repo == "atlas" })
    #expect(!log.seen.isEmpty && log.seen.allSatisfy { $0.repo == nil })

    model.repoFilter = .all
    #expect(model.filteredEvents == live)
    await model.loadOlderEvents()
    let seqs = model.filteredEvents.map(\.seq)
    #expect(seqs == Array(((5_000 - Int64(seqs.count) + 1)...5_000).reversed()))
}

@Test @MainActor func snoozeIsLocalReversibleAndLeavesGlobalCountIntact() throws {
    let model = makeModel()
    let ask = try #require(model.openAsks.first)
    let count = model.allOpenAsksCount
    let now = Date(timeIntervalSince1970: 9000)
    model.snooze(ask, at: now)
    #expect(model.allOpenAsksCount == count)
    #expect(model.snoozed(ask, at: now.addingTimeInterval(899)))
    #expect(!model.snoozed(ask, at: now.addingTimeInterval(900)))
    model.showAllRequests()
    #expect(!model.snoozed(ask, at: now))
}
