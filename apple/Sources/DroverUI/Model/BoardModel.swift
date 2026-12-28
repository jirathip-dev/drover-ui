// Thin `@Observable` board model: owns presentation state and delegates every API/SSE/reducer concern to Rust `DroverFFI`.
import DroverFFI
import Foundation
import SwiftUI

/// Lightweight toast notification displayed above the board and inside every open sheet.
public struct ToastNotice: Equatable, Sendable {
    /// Differs for every toast, even when the text repeats.
    public let id: UInt64
    public let text: String
    public let tone: Tone
    /// Tells the shared Rust rule whether a recovered board makes this toast stale.
    public let cause: FfiToastCause
}

/// Identifies an attached ask image open in the pinch-to-zoom lightbox.
public struct AskImageSelection: Identifiable, Equatable, Sendable {
    public let askID: String
    public let name: String
    public var id: String { "\(askID)/\(name)" }
}

/// Summarized fleet setup readiness derived from `snapshot.setup`.
public enum SetupReadiness: Equatable, Sendable {
    /// Setup endpoint failed, is not supported by this server, or has not loaded yet.
    case unavailable
    /// Setup endpoint responded, but no repository setup scans have been recorded yet.
    case unscanned
    /// Some repositories were scanned with zero gaps, while others remain unscanned.
    case partial(scanned: Int, total: Int)
    /// Every reported repository was scanned and zero readiness gaps remain.
    case ready(scannedRepos: Int)
    /// One or more setup gaps were detected across reported repositories.
    case gaps(total: Int, required: Int)

    public var headline: String {
        switch self {
        case .unavailable:
            "Setup scan unavailable"
        case .unscanned:
            "No setup scans yet"
        case .partial(let scanned, let total):
            "\(scanned)/\(total) repos scanned · 0 gaps"
        case .ready:
            "All repos ready"
        case .gaps(let total, let required):
            "\(total) readiness gap(s) (\(required) required)"
        }
    }

    public var shortSummary: String {
        switch self {
        case .unavailable:
            "Unavailable"
        case .unscanned:
            "No scans yet"
        case .partial(let scanned, let total):
            "\(scanned)/\(total) repos scanned"
        case .ready:
            "All repos ready"
        case .gaps(let total, _):
            "\(total) gap(s) detected"
        }
    }

    public var detail: String {
        switch self {
        case .unavailable:
            "Server did not report GET /api/v1/setup"
        case .unscanned:
            "No repository setup scans have run yet"
        case .partial:
            "Some repositories have not been scanned yet"
        case .ready, .gaps:
            "View required tools, secrets, and ratchet setup checks"
        }
    }

    public var iconName: String {
        switch self {
        case .unavailable:
            "info.circle"
        case .unscanned:
            "shield"
        case .partial:
            "shield.lefthalf.filled"
        case .ready:
            "checkmark.shield.fill"
        case .gaps:
            "exclamationmark.shield.fill"
        }
    }
}

/// Primary `@MainActor @Observable` view model for the Drover iPhone, iPad, and Mac app.
@MainActor
@Observable
public final class BoardModel {
    private(set) var lastSnapshotReceipt = Date.distantPast
    public private(set) var boardState: FfiBoardState = .empty {
        didSet {
            let live = { (state: FfiBoardState) in state.connection == .live && !state.stale }
            if live(boardState), !live(oldValue) { retryPets() }
        }
    }
    public private(set) var service: (any BoardService)?
    public private(set) var isDemoMode: Bool = false
    public private(set) var isRefreshing: Bool = false
    public private(set) var isLoadingOlderEvents: Bool = false
    /// What lies past the oldest event loaded for the current filter.
    public private(set) var eventsEnd: FfiEventsEnd = .more
    public private(set) var busyIDs: Set<String> = []
    public private(set) var toast: ToastNotice?
    private var lastToastID: UInt64 = 0
    private var toastTimer: Task<Void, Never>?
    private let toastSleep: @Sendable (Duration) async throws -> Void
    public private(set) var serverURL: String?

    public var selectedTab: BoardTab = .fleet
    /// Which repositories Queue, Lanes and Events show. Not saved, so every start and server shows the active ones.
    public var repoFilter: FfiRepoFilter = .active { didSet { leaveEventsFilter() } }
    /// The single selected repository, or `nil` while several are shown.
    public var selectedRepo: String? {
        if case .one(let name) = repoFilter { name } else { nil }
    }
    /// The filter resolved by the shared Active rule against the current repositories and lanes.
    var repoView: FfiRepoView {
        FfiRepoView(filter: repoFilter, repos: repos, lanes: snapshot.lanes)
    }
    /// What fleet actions cover. The active view never narrows them.
    var actionScope: String { repoFilterScope(filter: repoFilter) }
    public var searchText: String = "" { didSet { leaveEventsFilter() } }
    public var selectedEventKind: String? = nil { didSet { leaveEventsFilter() } }

    public var preferences: UserPreferences {
        didSet {
            preferencesStore.save(preferences)
        }
    }

    public var selectedQueueItem: FfiQueueEntry?
    public var selectedLane: FfiLaneInfo?
    public var selectedEvent: FfiEventRecord?
    public var selectedJob: FfiJobRecord?
    public var selectedAskImage: AskImageSelection?
    public private(set) var runningJobKeys: Set<String> = []
    public var showJobs = false
    public var showRequests = false
    var replyDrafts: [String: String] = [:]
    public var showBacklog: Bool = false
    public var showNewIssue: Bool = false
    public var showLimits: Bool = false
    public var showSetup: Bool = false
    public var showSettings: Bool = false
    public var showServerSetup: Bool = false
    /// Ask a tapped alert opened, scrolled into view by the requests sheet.
    public private(set) var focusedAskID: String?
    /// Set by an open sheet with unsaved edits; a tapped alert waits until they are saved or discarded.
    var hasUnsavedEdits = false {
        didSet {
            guard !hasUnsavedEdits, let link = waitingLink else { return }
            waitingLink = nil
            open(link)
        }
    }
    private var waitingLink: FfiDeepLink?

    /// Where the app is between leaving the screen and showing a board loaded after its return.
    private enum Presence { case here, away, returning }
    private var presence = Presence.here
    private var pushedAway = false
    /// Open asks up to the last loaded board, or `nil` before the first one from this server.
    private var knownAskIDs: Set<String>?
    /// Whether the server, not the board, alerts for asks that are new right now.
    private var serverAlerts: Bool { presence != .here && (pushedAway || push.status.on) }

    public let push: PushCoordinator
    public let appIcon = AppIconSetting()
    public let haptics = Haptics()
    public let share: FleetShare
    public let notifications: NotificationCoordinator
    private let credentials: any CredentialStore
    private let preferencesStore: any PreferencesStore
    private let cachePath: String?
    private let actorName: String
    private var subscription: (any BoardSubscription)?
    private var listeningTask: Task<Void, Never>?
    private var reconnectTask: Task<Void, Never>?
    private var reconnectAttempt: Int = 0
    private let reconnectBaseDelay: Duration
    private let reconnectSleep: @Sendable (Duration) async throws -> Void
    internal private(set) var generation: UInt64 = 0
    private var appliedStateRevision: UInt64 = 0
    private var streamToken: UInt64 = 0
    private var refreshToken: UInt64 = 0
    private var manualRefreshToken: UInt64 = 0
    private var connectAttemptToken: UInt64 = 0
    private var pendingConnectAttempt: UInt64?
    private var wantsLiveStream: Bool = false
    private let serviceFactory: @Sendable (FfiServerConfig) throws -> any BoardService
    /// Repos in view, group or raw kind, and search text. Each filter keeps its own cursor into the log.
    struct EventsFilterKey: Hashable {
        let view: FfiRepoView
        let group: String?
        let search: String

        var isEverything: Bool { view.showsAll() && group == nil && search.isEmpty }

        func matches(_ event: FfiEventRecord) -> Bool {
            guard view.shows(repo: event.repo) else { return false }
            if let group, !eventInGroup(kind: event.kind, dataJson: event.dataJson, group: group) { return false }
            return search.isEmpty || eventHasText(event: event, search: search)
        }
    }

    private struct PagedEventEntry {
        let event: FfiEventRecord
        var order: UInt64
    }

    private struct InFlightOlderEventsRequest {
        let token: UInt64
        let generation: UInt64
        let filter: EventsFilterKey
        var lostCoverage: Bool = false
    }

    private var liveRetainedEvents: [Int64: FfiEventRecord] = [:]
    private var pagedEvents: [Int64: PagedEventEntry] = [:]
    private var pagedEventOrder: UInt64 = 0
    private var liveWindowOldestSeq: Int64?
    private var liveWindowNewestSeq: Int64?
    private var unfilteredCoverageOldestSeq: Int64?
    private var eventCursors: [EventsFilterKey: Int64] = [:]
    private var eventHistoryEpoch: UInt64 = 0
    private var olderEventsRequestToken: UInt64 = 0
    private var loadedEventsFilter = EventsFilterKey(
        view: FfiRepoView(filter: .active, repos: [], lanes: []), group: nil, search: ""
    )
    private var inFlightOlderEvents: InFlightOlderEventsRequest?
    private var snoozedUntil: [String: Date] = [:]
    private var askImageCache: [String: Data] = [:]
    /// The pet on show in Add a pet, before anybody agreed to it.
    var shownPet: ShownPet?
    var petError: String?
    /// Pet pictures by their key. `nil` inside means that the picture cannot be read.
    private(set) var petArt: [String: PetArt?] = [:]
    /// Pictures on their way, so that screens and widgets that need the same one read and cut it once.
    @ObservationIgnored private var petLoads: [String: Task<Void, Never>] = [:]
    /// Changes when a missing picture is worth another try.
    private(set) var petRound = 0
    private let maxRetainedEvents: Int
    private let maxPagedEvents: Int

    public var hasPendingConnect: Bool { pendingConnectAttempt != nil }

    public static let defaultEventsLimit: UInt32 = 80
    public static let defaultMaxRetainedEvents: Int = 5_000
    public static let defaultMaxPagedEvents: Int = 5_000

    public init(
        service: (any BoardService)?,
        isDemoMode: Bool = false,
        credentials: any CredentialStore = ServerKeychain(),
        preferencesStore: any PreferencesStore = DefaultsPreferencesStore(),
        notifications: NotificationCoordinator = NotificationCoordinator(),
        push: PushCoordinator = PushCoordinator(),
        share: FleetShare = FleetShare(),
        cachePath: String? = nil,
        actorName: String = "ios",
        initialTab: BoardTab = .fleet,
        reconnectBaseDelay: Duration = .seconds(2),
        reconnectSleep: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) },
        toastSleep: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) },
        maxRetainedEvents: Int = BoardModel.defaultMaxRetainedEvents,
        maxPagedEvents: Int = BoardModel.defaultMaxPagedEvents,
        serviceFactory: @escaping @Sendable (FfiServerConfig) throws -> any BoardService = {
            try DroverFfiClient(config: $0)
        }
    ) {
        self.service = service
        self.isDemoMode = isDemoMode
        self.credentials = credentials
        self.preferencesStore = preferencesStore
        self.notifications = notifications
        self.push = push
        self.share = share
        self.cachePath = cachePath
        self.actorName = actorName
        self.reconnectBaseDelay = reconnectBaseDelay
        self.reconnectSleep = reconnectSleep
        self.toastSleep = toastSleep
        self.maxRetainedEvents = max(1, maxRetainedEvents)
        self.maxPagedEvents = max(1, maxPagedEvents)
        self.notifications.setMaxSeenEventSeqs(min(self.notifications.maxSeenEventSeqs, self.maxRetainedEvents))
        self.serviceFactory = serviceFactory
        self.preferences = preferencesStore.load()
        self.selectedTab = initialTab
        self.serverURL = service?.baseURLString
        if let service {
            service.setMaxRetainedEvents(UInt32(min(self.maxRetainedEvents, Int(UInt32.max))))
            self.applyBoardState(service.currentState())
        } else {
            self.showServerSetup = true
        }
        push.attach(isDemoMode ? nil : service)
    }

    /// Creates a `BoardModel` from process launch arguments, environment variables, or Keychain credentials.
    public static func launch(
        arguments: [String],
        environment: [String: String],
        credentials: any CredentialStore = ServerKeychain(),
        preferencesStore: any PreferencesStore = DefaultsPreferencesStore(),
        notifications: NotificationCoordinator = NotificationCoordinator(),
        cachePath: String? = nil,
        actorName: String = "ios"
    ) -> BoardModel {
        let rawTab = flagValue("-tab", in: arguments)
        let jobs = rawTab == "jobs" || rawTab == "ops"
        let initialTab = rawTab.flatMap(BoardTab.init(rawValue:)) ?? (jobs ? .queue : .fleet)
        let schemeOverride = flagValue("-scheme", in: arguments).map(SchemeID.migrated)

        let model: BoardModel
        if arguments.contains("-fixtures") {
            model = BoardModel(
                service: FixtureBoardService(),
                isDemoMode: true,
                credentials: credentials,
                preferencesStore: preferencesStore,
                notifications: notifications,
                cachePath: cachePath,
                actorName: actorName,
                initialTab: initialTab
            )
        } else {
            let envURL = trimmedNonEmpty(environment["DROVER_SERVER"])
            let envToken = trimmedNonEmpty(environment["DROVER_TOKEN"])
            let saved = credentials.load()
            let chosenURL = envURL ?? trimmedNonEmpty(saved?.url)
            let chosenToken = envToken ?? (chosenURL == saved?.url ? trimmedNonEmpty(saved?.token) : nil)

            if let url = chosenURL {
                let cfg = FfiServerConfig(
                    baseUrl: url,
                    bearerToken: chosenToken,
                    retryMs: 2_000,
                    timeoutSecs: 60,
                    cachePath: cachePath
                )
                if let client = try? DroverFfiClient(config: cfg) {
                    model = BoardModel(
                        service: client,
                        isDemoMode: false,
                        credentials: credentials,
                        preferencesStore: preferencesStore,
                        notifications: notifications,
                        cachePath: cachePath,
                        actorName: actorName,
                        initialTab: initialTab
                    )
                } else {
                    model = BoardModel(
                        service: nil,
                        credentials: credentials,
                        preferencesStore: preferencesStore,
                        notifications: notifications,
                        cachePath: cachePath,
                        actorName: actorName,
                        initialTab: initialTab
                    )
                    model.showToast("Invalid saved server URL: \(url)", tone: .bad)
                }
            } else {
                model = BoardModel(
                    service: nil,
                    credentials: credentials,
                    preferencesStore: preferencesStore,
                    notifications: notifications,
                    cachePath: cachePath,
                    actorName: actorName,
                    initialTab: initialTab
                )
            }
        }

        if let schemeOverride { model.preferences.followSystem = false; model.preferences.scheme = schemeOverride }
        if jobs { model.showJobs = true }
        if arguments.contains("-limits") { model.showLimits = true }
        if arguments.contains("-setup") { model.showSetup = true }
        if arguments.contains("-settings") { model.showSettings = true }
        return model
    }

    // MARK: - Derived Read-Only Projections (Thin Over Rust Snapshot)

    public var look: Look {
        Look(scheme: preferences.scheme.palette.dark ? .cleanDark : .cleanLight)
    }

    public var snapshot: FfiBoardSnapshot { boardState.snapshot }

    public var referenceNow: Int64 {
        let serverNow = snapshot.status?.now ?? snapshot.fetchedAt
        return serverNow > 0 ? serverNow : Int64(Date().timeIntervalSince1970)
    }

    public var repos: [FfiRepoStatus] {
        snapshot.status?.repos ?? []
    }

    public var openAsks: [FfiAskRecord] {
        snapshot.asks.filter { $0.status == "open" }
    }

    func snooze(_ ask: FfiAskRecord, at date: Date = .now) {
        snoozedUntil = snoozedUntil.filter { $0.value > date }
        snoozedUntil[ask.id] = date.addingTimeInterval(15 * 60)
    }

    func snoozed(_ ask: FfiAskRecord, at date: Date) -> Bool {
        (snoozedUntil[ask.id] ?? .distantPast) > date
    }

    func showAllRequests() {
        snoozedUntil.removeAll()
    }

    public var allOpenAsksCount: Int {
        snapshot.asks.filter { $0.status == "open" }.count
    }

    public var epicNames: [String: String] {
        var result = [String: String]()
        for issue in snapshot.issues {
            for label in issue.labels where label.lowercased().hasPrefix("epic:") {
                let slug = label.dropFirst(5).trimmingCharacters(in: .whitespacesAndNewlines)
                if !slug.isEmpty {
                    result["\(issue.repo)#\(issue.number)"] = slug
                    break
                }
            }
        }
        return result
    }

    public var filteredQueue: [FfiQueueEntry] {
        let view = repoView
        return snapshot.queue.filter { entry in
            guard view.shows(repo: entry.repo) else { return false }
            guard !searchText.isEmpty else { return true }
            let q = searchText.trimmingCharacters(in: .whitespaces).lowercased()
            let row = snapshot.presentation?.entries.first { $0.repo == entry.repo && $0.issue == entry.issue }
            return row?.search.contains(q) ?? false
        }
    }

    public func epicProgressLabel(_ slug: String, visible: Int) -> String {
        snapshot.presentation?.epics.first { $0.slug == slug }?.label ?? "0/\(visible) merged"
    }

    /// The title of an issue the board knows, from its open issue, queue record or merge.
    public func issueTitle(_ repo: String, _ issue: UInt64?) -> String? {
        guard let issue else { return nil }
        return snapshot.issues.first { $0.repo == repo && $0.number == issue }?.title
            ?? snapshot.queue.first { $0.repo == repo && $0.issue == issue }?.title
            ?? snapshot.recentDone.first { $0.repo == repo && $0.issue == issue }?.title
    }

    public var filteredRecentDone: [FfiRecentDone] {
        let view = repoView
        return snapshot.recentDone.filter { done in
            guard view.shows(repo: done.repo) else { return false }
            guard !searchText.isEmpty else { return true }
            let q = searchText.lowercased()
            return done.repo.lowercased().contains(q)
                || "#\(done.issue)".contains(q)
                || (done.title?.lowercased().contains(q) ?? false)
        }
    }

    public var allEvents: [FfiEventRecord] {
        var bySeq = pagedEvents.mapValues(\.event)
        for (seq, ev) in liveRetainedEvents { bySeq[seq] = ev }
        return bySeq.values.sorted { $0.seq > $1.seq }
    }

    public var eventKinds: [String] {
        ["important", "asks", "merges", "checks", "lanes", "queue"]
    }

    /// Events matching the current filter, down to where that filter has read the log without gaps.
    /// Rows another filter loaded from further back stay out until this one reaches them.
    public var filteredEvents: [FfiEventRecord] {
        let filter = eventsFilter
        let floor = coverageFloor(for: filter)
        return allEvents.filter { ev in
            if let floor, ev.seq < floor { return false }
            return filter.matches(ev)
        }
    }

    var eventsFilter: EventsFilterKey {
        EventsFilterKey(
            view: repoView,
            group: selectedEventKind,
            search: searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        )
    }

    /// Whether an empty list is still being filled rather than known to have no matches.
    public var eventsPending: Bool {
        isLoadingOlderEvents || wantsOlderEvents(shown: 0, nearEnd: false)
    }

    private func wantsOlderEvents(shown: Int, nearEnd: Bool) -> Bool {
        service != nil && !isLoadingOlderEvents && liveWindowOldestSeq != nil
            && eventsLoadByThemselves(end: eventsEnd, shown: UInt64(shown), nearEnd: nearEnd)
    }

    private func coverageFloor(for filter: EventsFilterKey) -> Int64? {
        [liveWindowOldestSeq, eventCursors[filter], unfilteredCoverageOldestSeq].compactMap { $0 }.min()
    }

    /// Ignores the load still running for the previous filter.
    private func leaveEventsFilter() {
        let filter = eventsFilter
        guard filter != loadedEventsFilter else { return }
        loadedEventsFilter = filter
        cancelOlderEvents()
        eventCursors = eventCursors.filter { $0.key.search.isEmpty || $0.key == filter }
    }

    private func cancelOlderEvents() {
        olderEventsRequestToken &+= 1
        inFlightOlderEvents = nil
        isLoadingOlderEvents = false
        eventsEnd = .more
    }

    public var filteredLanes: [FfiLaneInfo] {
        let view = repoView
        return snapshot.lanes
            .filter { lane in
                guard view.shows(repo: lane.repo) else { return false }
                guard !searchText.isEmpty else { return true }
                let q = searchText.lowercased()
                let row = presentation(for: lane)
                if row?.title.localizedCaseInsensitiveContains(q) == true
                    || row?.reference.localizedCaseInsensitiveContains(q) == true
                    || row?.details.contains(where: { ($0.full ?? $0.label).localizedCaseInsensitiveContains(q) }) == true {
                    return true
                }
                return lane.state.localizedCaseInsensitiveContains(q) || lane.name.lowercased().contains(q)
                    || (lane.repo?.lowercased().contains(q) ?? false)
                    || (lane.role?.lowercased().contains(q) ?? false)
                    || (laneModel(lane: lane).map { $0.full ?? $0.label }?.localizedCaseInsensitiveContains(q) ?? false)
                    || (lane.account?.lowercased().contains(q) ?? false)
            }
            .sorted { lhs, rhs in
                if lhs.isLive != rhs.isLive { return lhs.isLive && !rhs.isLive }
                return lhs.name < rhs.name
            }
    }

    /// Pull requests whose check runs now, by the rule Web and desktop use.
    public var filteredTests: [FfiTestRow] {
        let view = repoView
        let query = searchText.lowercased()
        return (snapshot.presentation?.tests ?? []).filter { test in
            view.shows(repo: test.repo) && (query.isEmpty || test.search.contains(query))
        }
    }

    /// The number on the Lanes tab: agents and running checks together.
    public var lanesTabCount: Int {
        snapshot.presentation.map { Int($0.lanesCount) } ?? liveLaneCount
    }

    public var liveLaneCount: Int {
        snapshot.lanes.filter(\.isLive).count
    }

    public var backlogIssues: [FfiFleetIssue] {
        let queuedKeys = Set(snapshot.queue.map { "\($0.repo)#\($0.issue)" })
        return snapshot.issues.filter { issue in
            !issue.queued && !queuedKeys.contains("\(issue.repo)#\(issue.number)")
        }
    }

    public var totalSetupGaps: Int {
        snapshot.setup?.repos.reduce(0) { $0 + $1.gaps.count } ?? 0
    }

    public var requiredSetupGaps: Int {
        snapshot.setup?.repos.reduce(0) { $0 + $1.gaps.filter(\.required).count } ?? 0
    }

    public var setupReadiness: SetupReadiness {
        guard let setup = snapshot.setup else { return .unavailable }
        guard !setup.repos.isEmpty else { return .unscanned }
        let total = setup.repos.reduce(0) { $0 + $1.gaps.count }
        let required = setup.repos.reduce(0) { $0 + $1.gaps.filter(\.required).count }
        if total > 0 {
            return .gaps(total: total, required: required)
        }
        let scannedCount = setup.repos.filter { $0.scannedAt != nil }.count
        if scannedCount == 0 {
            return .unscanned
        }
        if scannedCount < setup.repos.count {
            return .partial(scanned: scannedCount, total: setup.repos.count)
        }
        return .ready(scannedRepos: scannedCount)
    }

    public var jobs: [FfiJobRecord]? {
        snapshot.jobs
    }

    public var jobsSupported: Bool {
        snapshot.jobs != nil
    }

    public var runningJobsCount: Int {
        guard let jobs = snapshot.jobs else { return 0 }
        return jobs.filter {
            JobFormatting.effectiveStatus(for: $0, lanes: snapshot.lanes, runningKeys: runningJobKeys).isRunning
        }.count
    }

    public func groupedJobs(now nowSecs: Int64? = nil, matching search: String = "") -> (active: [JobRepoGroup], paused: [JobRepoGroup]) {
        guard let jobs = snapshot.jobs else { return ([], []) }
        let refNow = nowSecs ?? (snapshot.fetchedAt > 0 ? snapshot.fetchedAt : Int64(Date().timeIntervalSince1970))
        return JobFormatting.groupByRepo(
            jobs: jobs.filter { search.isEmpty || $0.job.localizedCaseInsensitiveContains(search)
                || $0.repo.localizedCaseInsensitiveContains(search) },
            repos: repos,
            lanes: snapshot.lanes,
            runningKeys: runningJobKeys,
            now: refNow
        )
    }

    public func queuedCount(for repo: String) -> Int {
        snapshot.queue.filter { $0.repo == repo }.count
    }

    public func maxRounds(for repo: String) -> UInt32 {
        repos.first(where: { $0.name == repo })?.maxRounds ?? 0
    }

    public func repoStatus(named name: String) -> FfiRepoStatus? {
        repos.first(where: { $0.name == name })
    }

    // MARK: - Lifecycle & Live SSE Stream

    func isCurrentConnection(_ captured: any BoardService, generation gen: UInt64) -> Bool {
        generation == gen && service === captured
    }

    @discardableResult
    func applyBoardState(_ next: FfiBoardState) -> Bool {
        guard next.revision >= appliedStateRevision else { return false }
        appliedStateRevision = next.revision
        if next.snapshot.fetchedAt != snapshot.fetchedAt, !next.stale, next.snapshot.fetchedAt > 0 {
            lastSnapshotReceipt = .now
        }
        boardState = next
        leaveEventsFilter()
        mergeLiveEvents(next.snapshot.events)
        if let openJob = selectedJob,
            let latest = next.snapshot.jobs?.first(where: { $0.id == openJob.id })
        {
            selectedJob = latest
        }
        clearRecoveredToast()
        shareFleet()
        return true
    }

    private func resetEventHistory() {
        eventHistoryEpoch &+= 1
        inFlightOlderEvents?.lostCoverage = true
        eventsEnd = .more
        liveRetainedEvents = [:]
        pagedEvents = [:]
        pagedEventOrder = 0
        liveWindowOldestSeq = nil
        liveWindowNewestSeq = nil
        unfilteredCoverageOldestSeq = nil
        eventCursors = [:]
        notifications.resetEventDeduplication()
    }

    private func mergeLiveEvents(_ events: [FfiEventRecord]) {
        guard !events.isEmpty else {
            if !liveRetainedEvents.isEmpty || !pagedEvents.isEmpty
                || liveWindowOldestSeq != nil || liveWindowNewestSeq != nil
            {
                resetEventHistory()
            }
            return
        }
        let seqs = events.map(\.seq)
        guard let nextMin = seqs.min(), let nextMax = seqs.max() else { return }

        if let oldest = liveWindowOldestSeq, let newest = liveWindowNewestSeq {
            // If the live window jumped past our observed range without overlap (e.g. >80 events
            // elapsed while offline) or the server's newest sequence rewound below our observed
            // newest sequence (including overlapping rewinds like 1...100 -> 1...20), discard
            // prior history so `allEvents` never displays stale events or an unfillable hole and
            // "Load older" walks continuously back from `nextMin`.
            let jumpedForward = newest < Int64.max && nextMin > newest + 1
            let rewound = nextMax < newest
            if jumpedForward || rewound {
                resetEventHistory()
                liveWindowOldestSeq = nextMin
                liveWindowNewestSeq = nextMax
            } else {
                liveWindowOldestSeq = min(oldest, nextMin)
                liveWindowNewestSeq = max(newest, nextMax)
            }
        } else {
            liveWindowOldestSeq = nextMin
            liveWindowNewestSeq = nextMax
        }

        for ev in events {
            liveRetainedEvents[ev.seq] = ev
        }
        trimLiveRetainedEventsIfNeeded()
    }

    private func trimLiveRetainedEventsIfNeeded() {
        guard liveRetainedEvents.count > maxRetainedEvents else { return }
        let keepSeqs = liveRetainedEvents.keys.sorted(by: >).prefix(maxRetainedEvents)
        guard let floorSeq = keepSeqs.last else { return }
        var evicted: [FfiEventRecord] = []
        liveRetainedEvents = liveRetainedEvents.filter { seq, event in
            if seq >= floorSeq {
                return true
            }
            if pagedEvents[seq] == nil {
                evicted.append(event)
            }
            return false
        }
        if let oldest = liveWindowOldestSeq, oldest < floorSeq {
            liveWindowOldestSeq = floorSeq
            unfilteredCoverageOldestSeq = nil
        }
        guard !evicted.isEmpty else { return }
        unfilteredCoverageOldestSeq = nil
        for key in Array(eventCursors.keys) {
            if evicted.contains(where: { key.matches($0) }) {
                eventCursors.removeValue(forKey: key)
                if key == loadedEventsFilter { eventsEnd = .more }
            }
        }
        if let inFlight = inFlightOlderEvents,
            evicted.contains(where: { inFlight.filter.matches($0) })
        {
            inFlightOlderEvents?.lostCoverage = true
        }
    }

    private func trimPagedEventsIfNeeded(activeFilter: EventsFilterKey) {
        guard pagedEvents.count > maxPagedEvents else { return }
        // Evict the least-recently-fetched paged events so the newly fetched page for any filter
        // (even when switching from older sparse history to newer history) is always retained.
        let removeCount = pagedEvents.count - maxPagedEvents
        let evicted = pagedEvents.values
            .sorted { $0.order < $1.order }
            .prefix(removeCount)
        for entry in evicted {
            pagedEvents.removeValue(forKey: entry.event.seq)
        }
        unfilteredCoverageOldestSeq = nil
        for key in Array(eventCursors.keys) where key != activeFilter {
            if evicted.contains(where: { key.matches($0.event) }) {
                eventCursors.removeValue(forKey: key)
            }
        }
    }

    public func start() async {
        await notifications.refreshPermission()
        applyAlertSettings()
        push.sync(again: true)
        guard service != nil else { return }
        wantsLiveStream = true
        reconnectTask?.cancel()
        reconnectTask = nil
        if presence == .away { presence = .returning }
        await performRefresh()
    }

    /// Leaves new asks to the server's alerts, when push is on, until a board loaded after the next `start()`.
    public func leaveScreen() {
        pushedAway = push.status.on || (presence != .here && pushedAway)
        presence = .away
    }

    public func stop() {
        leaveScreen()
        suspendSubscription()
        wantsLiveStream = false
        reconnectAttempt = 0
    }

    private func suspendSubscription() {
        streamToken &+= 1
        reconnectTask?.cancel()
        reconnectTask = nil
        subscription?.cancel()
        subscription = nil
        listeningTask?.cancel()
        listeningTask = nil
    }

    private func startSubscription(for captured: any BoardService, generation gen: UInt64) {
        reconnectTask?.cancel()
        reconnectTask = nil
        let ear = Ear()
        streamToken &+= 1
        let token = streamToken
        do {
            guard let sub = try captured.subscribe(
                doneHours: preferences.doneWindow.rawValue,
                eventsLimit: Self.defaultEventsLimit,
                listener: ear
            ) else {
                return
            }
            subscription = sub
            listeningTask = Task { [weak self] in
                for await update in ear.stream {
                    await self?.handleStreamUpdate(update, generation: gen, streamToken: token)
                }
                self?.handleStreamFinished(generation: gen, streamToken: token)
            }
        } catch {
            showToast(error.localizedDescription, tone: .bad, cause: .boardRead)
            if wantsLiveStream, Self.shouldAutoReconnect(after: error as? FfiError) {
                scheduleReconnect(for: captured, generation: gen)
            }
        }
    }

    private func handleStreamUpdate(_ update: BoardUpdate, generation gen: UInt64, streamToken token: UInt64) async {
        guard generation == gen, streamToken == token else { return }
        switch update {
        case .state(let next):
            guard applyBoardState(next) else { return }
            if next.connection == .live {
                reconnectAttempt = 0
            }
            feelNewAsks(next)
            await announce(next)
        case .connection(let conn):
            if conn == .live {
                reconnectAttempt = 0
                push.sync()
            }
            boardState = FfiBoardState(
                revision: boardState.revision,
                connection: conn,
                snapshot: boardState.snapshot,
                stale: conn != .live,
                refreshNeeded: boardState.refreshNeeded,
                lastError: boardState.lastError,
                sseReconnects: boardState.sseReconnects,
                lastEventId: boardState.lastEventId
            )
        case .event:
            break
        case .end(let err):
            clearEndedStream(generation: gen, streamToken: token, error: err)
            if let err {
                showToast("Stream ended: \(err.localizedDescription)", tone: .bad, cause: .boardRead)
            }
        }
    }

    private func handleStreamFinished(generation gen: UInt64, streamToken token: UInt64) {
        clearEndedStream(generation: gen, streamToken: token, error: nil)
    }

    private func clearEndedStream(generation gen: UInt64, streamToken token: UInt64, error: FfiError?) {
        guard generation == gen, streamToken == token else { return }
        guard subscription != nil || listeningTask != nil else { return }
        subscription?.cancel()
        subscription = nil
        listeningTask = nil
        boardState = FfiBoardState(
            revision: boardState.revision,
            connection: .disconnected,
            snapshot: boardState.snapshot,
            stale: true,
            refreshNeeded: boardState.refreshNeeded,
            lastError: error?.localizedDescription ?? boardState.lastError,
            sseReconnects: boardState.sseReconnects,
            lastEventId: boardState.lastEventId
        )
        if wantsLiveStream, let captured = service, isCurrentConnection(captured, generation: gen),
            Self.shouldAutoReconnect(after: error)
        {
            scheduleReconnect(for: captured, generation: gen)
        }
    }

    private func scheduleReconnect(for captured: any BoardService, generation gen: UInt64) {
        guard wantsLiveStream, isCurrentConnection(captured, generation: gen), subscription == nil else { return }
        reconnectTask?.cancel()
        let multiplier = min(1 << min(reconnectAttempt, 4), 16)
        reconnectAttempt += 1
        let delay = reconnectBaseDelay * multiplier
        let sleep = reconnectSleep
        reconnectTask = Task { [weak self] in
            do {
                try await sleep(delay)
            } catch {
                return
            }
            guard !Task.isCancelled else { return }
            await self?.attemptReconnect(for: captured, generation: gen)
        }
    }

    private func attemptReconnect(for captured: any BoardService, generation gen: UInt64) async {
        reconnectTask = nil
        guard wantsLiveStream, isCurrentConnection(captured, generation: gen), subscription == nil else { return }
        refreshToken &+= 1
        let reqToken = refreshToken
        let requestedDoneHours = preferences.doneWindow.rawValue
        boardState = FfiBoardState(
            revision: boardState.revision,
            connection: .reconnecting,
            snapshot: boardState.snapshot,
            stale: true,
            refreshNeeded: boardState.refreshNeeded,
            lastError: boardState.lastError,
            sseReconnects: boardState.sseReconnects + 1,
            lastEventId: boardState.lastEventId
        )
        do {
            let next = try await captured.refresh(
                doneHours: requestedDoneHours,
                eventsLimit: Self.defaultEventsLimit
            )
            guard wantsLiveStream, isCurrentConnection(captured, generation: gen),
                refreshToken == reqToken
            else { return }
            guard preferences.doneWindow.rawValue == requestedDoneHours else {
                if subscription == nil, reconnectTask == nil {
                    scheduleReconnect(for: captured, generation: gen)
                }
                return
            }
            await showRefreshed(next)
            if wantsLiveStream, subscription == nil, isCurrentConnection(captured, generation: gen),
                refreshToken == reqToken, preferences.doneWindow.rawValue == requestedDoneHours
            {
                startSubscription(for: captured, generation: gen)
            }
        } catch {
            guard wantsLiveStream, isCurrentConnection(captured, generation: gen),
                refreshToken == reqToken, subscription == nil
            else { return }
            boardState = FfiBoardState(
                revision: boardState.revision,
                connection: .disconnected,
                snapshot: boardState.snapshot,
                stale: true,
                refreshNeeded: boardState.refreshNeeded,
                lastError: error.localizedDescription,
                sseReconnects: boardState.sseReconnects,
                lastEventId: boardState.lastEventId
            )
            if Self.shouldAutoReconnect(after: error as? FfiError) {
                scheduleReconnect(for: captured, generation: gen)
            }
        }
    }

    private func showRefreshed(_ next: FfiBoardState) async {
        let applied = applyBoardState(next)
        let pushed = serverAlerts
        if applied { feelNewAsks(next) }
        if presence == .returning { presence = .here }
        if applied { await announce(next, asksPushed: pushed) }
    }

    /// The only board update that is felt: a new question while the app is open. Paused repositories stay quiet.
    private func feelNewAsks(_ next: FfiBoardState) {
        guard !next.stale, next.snapshot.fetchedAt > 0 else { return }
        let new = openAsks.filter { knownAskIDs?.contains($0.id) == false }
        knownAskIDs = (knownAskIDs ?? []).union(openAsks.map(\.id))
        if presence == .here, new.contains(where: { repoStatus(named: $0.repo)?.paused != true }) {
            haptics.play(.needsYou)
        }
    }

    private func announce(_ next: FfiBoardState, asksPushed: Bool? = nil) async {
        await notifications.process(
            state: next, settings: preferences.alerts, asksPushed: asksPushed ?? serverAlerts
        )
    }

    /// Mirrors Rust `ClientError::stops_stream()` (`401`, `403`, `404`, `BadUrl`, `Local`).
    private static func shouldAutoReconnect(after error: FfiError?) -> Bool {
        guard let error else { return true }
        switch error {
        case .Http(let status, _):
            return status != 401 && status != 403 && status != 404
        case .BadUrl, .Local:
            return false
        case .Network, .Decode, .Cache:
            return true
        }
    }

    public func refresh() async {
        await performRefresh()
    }

    private func performRefresh() async {
        guard let captured = service else { return }
        let gen = generation
        refreshToken &+= 1
        let reqToken = refreshToken
        manualRefreshToken &+= 1
        let manualToken = manualRefreshToken
        let requestedDoneHours = preferences.doneWindow.rawValue
        isRefreshing = true
        defer { if generation == gen, manualRefreshToken == manualToken { isRefreshing = false } }
        do {
            let next = try await captured.refresh(
                doneHours: requestedDoneHours,
                eventsLimit: Self.defaultEventsLimit
            )
            guard isCurrentConnection(captured, generation: gen), refreshToken == reqToken else { return }
            guard preferences.doneWindow.rawValue == requestedDoneHours else {
                if wantsLiveStream, subscription == nil, reconnectTask == nil {
                    scheduleReconnect(for: captured, generation: gen)
                }
                return
            }
            if next.connection == .live, next.revision >= appliedStateRevision { reconnectAttempt = 0 }
            await showRefreshed(next)
            if wantsLiveStream, subscription == nil, isCurrentConnection(captured, generation: gen),
                refreshToken == reqToken, preferences.doneWindow.rawValue == requestedDoneHours
            {
                startSubscription(for: captured, generation: gen)
            }
        } catch {
            guard isCurrentConnection(captured, generation: gen), refreshToken == reqToken else { return }
            let windowMatches = preferences.doneWindow.rawValue == requestedDoneHours
            if windowMatches {
                showToast(error.localizedDescription, tone: .bad, cause: .boardRead)
            }
            if wantsLiveStream, subscription == nil {
                boardState = FfiBoardState(
                    revision: boardState.revision,
                    connection: .disconnected,
                    snapshot: boardState.snapshot,
                    stale: true,
                    refreshNeeded: boardState.refreshNeeded,
                    lastError: error.localizedDescription,
                    sseReconnects: boardState.sseReconnects,
                    lastEventId: boardState.lastEventId
                )
                if Self.shouldAutoReconnect(after: error as? FfiError) {
                    if reconnectTask == nil {
                        scheduleReconnect(for: captured, generation: gen)
                    }
                } else {
                    reconnectTask?.cancel()
                    reconnectTask = nil
                }
            }
        }
    }

    public func setDoneWindow(_ window: DoneWindow) async {
        guard preferences.doneWindow != window else { return }
        preferences.doneWindow = window
        if service != nil {
            let shouldResumeStream = wantsLiveStream || subscription != nil
            suspendSubscription()
            wantsLiveStream = shouldResumeStream
            await performRefresh()
        }
    }

    // MARK: - Connection & Demo Switching

    public func cancelPendingConnect() {
        connectAttemptToken &+= 1
        pendingConnectAttempt = nil
    }

    public func connect(url rawURL: String, token rawToken: String?) async throws {
        try Task.checkCancellation()
        let trimmedURL = rawURL.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedToken = Self.trimmedNonEmpty(rawToken)
        connectAttemptToken &+= 1
        let attempt = connectAttemptToken
        pendingConnectAttempt = attempt
        let gen = generation
        defer {
            if pendingConnectAttempt == attempt {
                pendingConnectAttempt = nil
            }
        }
        let cfg = FfiServerConfig(
            baseUrl: trimmedURL,
            bearerToken: trimmedToken,
            retryMs: 2_000,
            timeoutSecs: 60,
            cachePath: cachePath
        )
        let client = try serviceFactory(cfg)
        let health = try await client.health()
        try Task.checkCancellation()
        guard connectAttemptToken == attempt, generation == gen else {
            throw CancellationError()
        }
        guard health.ok else {
            throw FfiError.Local(message: "Server health check failed for \(client.baseURLString)")
        }
        pendingConnectAttempt = nil
        let previousCredentials = credentials.load()
        let nextCredentials = StoredServer(url: client.baseURLString, token: trimmedToken)
        let credentialsChanged: Bool = if let previousCredentials {
            Self.normalizedServerURL(previousCredentials.url) != Self.normalizedServerURL(nextCredentials.url)
                || Self.trimmedNonEmpty(previousCredentials.token) != nextCredentials.token
        } else if let currentURL = serverURL {
            Self.normalizedServerURL(currentURL) != Self.normalizedServerURL(nextCredentials.url)
        } else {
            false
        }
        try credentials.save(nextCredentials)
        if credentialsChanged {
            invalidateOfflineCache()
        }
        replaceService(client, isDemo: false)
        showServerSetup = false
        showToast("Connected to \(client.baseURLString)", tone: .good)
        await start()
    }

    public func useDemoFixtures() async {
        replaceService(FixtureBoardService(), isDemo: true)
        showServerSetup = false
        showToast("Demo mode active (offline fixtures)", tone: .accent)
        await start()
    }

    public func disconnect() {
        cancelPendingConnect()
        stop()
        presence = .here
        generation &+= 1
        appliedStateRevision = 0
        refreshToken &+= 1
        manualRefreshToken &+= 1
        cancelOlderEvents()
        notifications.reset()
        knownAskIDs = nil
        isRefreshing = false
        busyIDs.removeAll()
        runningJobKeys.removeAll()
        invalidateOfflineCache()
        var clearError: Error?
        do {
            try credentials.clear()
        } catch {
            clearError = error
        }
        service = nil
        push.attach(nil)
        share.leave()
        isDemoMode = false
        serverURL = nil
        boardState = .empty
        resetEventHistory()
        askImageCache = [:]
        petArt = [:]
        petLoads = [:]
        resetConnectionScopedUIState()
        showSettings = false
        showServerSetup = true
        if let clearError {
            showToast("Disconnected, but failed to clear saved credentials: \(clearError.localizedDescription)", tone: .bad)
        }
    }

    public func clearOfflineCache() {
        do {
            try service?.clearCache()
            if let cachePath, FileManager.default.fileExists(atPath: cachePath) {
                try FileManager.default.removeItem(atPath: cachePath)
            }
            showToast("Offline cache cleared", tone: .good)
        } catch {
            showToast(error.localizedDescription, tone: .bad)
        }
    }

    private func invalidateOfflineCache() {
        try? service?.clearCache()
        if let cachePath {
            try? FileManager.default.removeItem(atPath: cachePath)
        }
    }

    private static func normalizedServerURL(_ url: String) -> String {
        url.trimmingCharacters(in: .whitespacesAndNewlines).trimmingCharacters(in: CharacterSet(charactersIn: "/"))
    }

    private func replaceService(_ next: any BoardService, isDemo: Bool) {
        cancelPendingConnect()
        stop()
        presence = .here
        generation &+= 1
        appliedStateRevision = 0
        refreshToken &+= 1
        manualRefreshToken &+= 1
        cancelOlderEvents()
        notifications.reset()
        knownAskIDs = nil
        isRefreshing = false
        busyIDs.removeAll()
        runningJobKeys.removeAll()
        service = next
        isDemoMode = isDemo
        push.attach(isDemo ? nil : next)
        share.leave()
        serverURL = next.baseURLString
        resetEventHistory()
        askImageCache = [:]
        petArt = [:]
        petLoads = [:]
        resetConnectionScopedUIState()
        next.setMaxRetainedEvents(UInt32(min(self.maxRetainedEvents, Int(UInt32.max))))
        applyBoardState(next.currentState())
    }

    private func resetConnectionScopedUIState() {
        showAllRequests()
        repoFilter = .active
        selectedEventKind = nil
        searchText = ""
        selectedQueueItem = nil
        selectedLane = nil
        selectedEvent = nil
        selectedJob = nil
        selectedAskImage = nil
        showJobs = false
        showRequests = false
        replyDrafts.removeAll()
        showBacklog = false
        showNewIssue = false
        showLimits = false
        showSetup = false
        focusedAskID = nil
        waitingLink = nil
        shownPet = nil
        petError = nil
        hasUnsavedEdits = false
    }

    // MARK: - Alerts, Widgets & Live Activity

    /// Turns alerts on, asking iOS for permission first, or off.
    public func setAlerts(_ on: Bool) async {
        let granted = on ? await notifications.enableAlerts() : false
        preferences.alerts.enabled = granted
        applyAlertSettings()
    }

    private func applyAlertSettings() {
        push.setAlerts(wanted: preferences.alerts.enabled, permitted: notifications.permission.isGranted)
    }

    private func shareFleet() {
        guard let service, !isDemoMode else { return }
        share.publish(from: service, still: { [weak self] in await self?.still($0, row: $1) }) { [weak self] counters, redraw in
            guard let self, !boardState.stale else { return }
            push.fleetChanged(counters, redraw: redraw)
        }
    }

    /// Handles a server alert that arrived while the app is open; `false` when the board raises the same ask itself.
    func receive(_ alert: FfiPushAlert?) -> Bool {
        var covered = false
        if let alert, case .ask(let id) = alert.link {
            covered = alert.shownInApp && preferences.alerts.enabled
                && boardState.connection == .live && !boardState.stale && !serverAlerts
                && notifications.promiseAsk(id)
            if !covered { notifications.markAskSeen(id) }
        }
        Task { await refresh() }
        return !covered
    }

    /// Opens a `drover://` link from a widget or Live Activity.
    public func open(url: URL) {
        guard let link = parseDeepLink(url: url.absoluteString) else { return }
        open(link)
    }

    /// Opens what an alert, widget or Live Activity points at, after any unsaved edits are dealt with.
    public func open(_ link: FfiDeepLink) {
        guard service != nil else { return }
        if case .ask(let id) = link { notifications.markAskSeen(id) }
        guard !hasUnsavedEdits else {
            waitingLink = link
            showToast("Save or discard your edits to open the alert", tone: .bad)
            return
        }
        closeSheets()
        switch link {
        case .status: showLimits = true
        case .lanes: selectedTab = .lanes
        case .fleet: selectedTab = .fleet
        case .ask(let id):
            focusedAskID = id
            snoozedUntil[id] = nil
            showRequests = true
            Task { await confirmAsk(id) }
        }
    }

    /// Whether the Lock Screen switch can be used now; a watch that is on can always be turned off.
    public var canSwitchWatch: Bool {
        push.isPinned || (!isDemoMode && share.latest != nil && !push.watchBlocked)
    }

    /// What stands under the Lock Screen switch: why it cannot work, or why the activity is still there.
    public var watchNote: String? {
        if isDemoMode || service == nil, !push.isPinned { return "Connect to a server first" }
        return push.watchNote ?? (canSwitchWatch ? nil : "Waiting for the board to load")
    }

    /// Keeps the fleet's Live Activity on the Lock Screen, or lets it go.
    public func showFleetOnLockScreen(_ on: Bool) {
        guard on != push.isPinned, canSwitchWatch else { return }
        if !on {
            push.unpin()
        } else if let counters = share.latest?.counters {
            push.pin(counters)
        }
    }

    private func confirmAsk(_ id: String) async {
        let gen = generation
        let known = { self.openAsks.contains { $0.id == id } }
        guard !known() else { return }
        await refresh()
        guard generation == gen, focusedAskID == id, !boardState.stale, !known() else { return }
        showToast("That question is no longer open", tone: .neutral)
    }

    private func closeSheets() {
        selectedQueueItem = nil
        selectedLane = nil
        selectedEvent = nil
        selectedJob = nil
        selectedAskImage = nil
        focusedAskID = nil
        showJobs = false
        showRequests = false
        showBacklog = false
        showNewIssue = false
        showLimits = false
        showSetup = false
        showSettings = false
        showServerSetup = false
    }

    // MARK: - Board Mutations (Thin Delegates to Rust FFI)

    public func answerAsk(_ ask: FfiAskRecord, choice: String) async {
        let trimmed = choice.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let captured = service, !trimmed.isEmpty else { return }
        let gen = generation
        await performBusy("ask:\(ask.id)", generation: gen) {
            do {
                _ = try await captured.answerAsk(id: ask.id, choice: trimmed, actor: self.actorName)
            } catch {
                if self.isCurrentConnection(captured, generation: gen) {
                    self.haptics.play(.failed(error.localizedDescription))
                }
                throw error
            }
            guard self.isCurrentConnection(captured, generation: gen) else { return }
            self.haptics.play(.answered)
            self.applyBoardState(captured.currentState())
            self.replyDrafts.removeValue(forKey: ask.id)
            self.showToast("Answered: \(trimmed)", tone: .good)
            await self.refresh()
        }
    }

    public func loadAskImage(askID: String, name: String) async -> Data? {
        let key = "\(askID)/\(name)"
        if let cached = askImageCache[key] { return cached }
        guard let captured = service else { return nil }
        let gen = generation
        guard let data = try? await captured.askImage(id: askID, name: name) else { return nil }
        guard isCurrentConnection(captured, generation: gen) else { return nil }
        askImageCache[key] = data
        return data
    }

    func loadPets(_ pictures: Set<FfiPicture>) async {
        for picture in pictures where art(for: picture) == nil {
            if petArt[picture.key] == nil { await loadPet(picture) }
            if case .some(.none) = petArt[picture.key], petArt[picture.own.key] == nil { await loadPet(picture.own) }
        }
    }

    private func loadPet(_ picture: FfiPicture) async {
        let gen = generation
        let load = petLoads[picture.key] ?? Task { await readPet(picture) }
        petLoads[picture.key] = load
        await load.value
        if generation == gen { petLoads[picture.key] = nil }
    }

    private func readPet(_ picture: FfiPicture) async {
        let (captured, gen) = (service, generation)
        var data: Data?
        if let sheet = picture.sheet {
            data = try? await captured?.petSheet(sheet: sheet)
        } else {
            data = builtInPet(id: picture.id)
        }
        let art = await Task.detached { data.flatMap { PetArt(data: $0) } }.value
        guard generation == gen else { return }
        petArt[picture.key] = .some(art)
    }

    func keepArt(_ art: PetArt?, for picture: FfiPicture) { petArt[picture.key] = .some(art) }

    private func retryPets() {
        petArt = petArt.filter { $0.value != nil }
        petRound += 1
    }

    public func moveToTop(_ entry: FfiQueueEntry) async {
        guard let captured = service else { return }
        let gen = generation
        await performBusy("queue:\(entry.id)", generation: gen) {
            let order = captured.moveToTopOrder(repo: entry.repo, issue: entry.issue)
            let ok = try await captured.queueReorder(repo: entry.repo, order: order, actor: self.actorName)
            guard self.isCurrentConnection(captured, generation: gen) else { return }
            self.applyBoardState(captured.currentState())
            if ok {
                self.showToast("Moved \(entry.repo)#\(entry.issue) to top", tone: .good)
            } else {
                self.showToast("Could not move \(entry.repo)#\(entry.issue) to top", tone: .bad)
            }
            await self.refresh()
        }
    }

    public func togglePark(_ entry: FfiQueueEntry) async {
        guard let captured = service else { return }
        let gen = generation
        let shouldPark = entry.stage != .parked
        await performBusy("park:\(entry.id)", generation: gen) {
            let result = try await captured.queueSetParked(
                repo: entry.repo, issue: entry.issue, parked: shouldPark, actor: self.actorName
            )
            guard self.isCurrentConnection(captured, generation: gen) else { return }
            self.applyBoardState(captured.currentState())
            if result.ok && result.parked == shouldPark {
                if result.changed {
                    self.showToast(
                        shouldPark ? "Parked \(entry.repo)#\(entry.issue)" : "Unparked \(entry.repo)#\(entry.issue)",
                        tone: .good
                    )
                } else {
                    self.showToast(
                        shouldPark
                            ? "\(entry.repo)#\(entry.issue) already parked"
                            : "\(entry.repo)#\(entry.issue) already unparked",
                        tone: .neutral
                    )
                }
            } else {
                self.showToast(
                    shouldPark
                        ? "Could not park \(entry.repo)#\(entry.issue)"
                        : "Could not unpark \(entry.repo)#\(entry.issue)",
                    tone: .bad
                )
            }
            await self.refresh()
        }
    }

    public func removeFromQueue(_ entry: FfiQueueEntry) async {
        guard let captured = service else { return }
        let gen = generation
        await performBusy("rm:\(entry.id)", generation: gen) {
            let removed = try await captured.queueRemove(repo: entry.repo, issue: entry.issue)
            guard self.isCurrentConnection(captured, generation: gen) else { return }
            self.applyBoardState(captured.currentState())
            if removed {
                if self.selectedQueueItem?.id == entry.id { self.selectedQueueItem = nil }
                self.showToast("Removed \(entry.repo)#\(entry.issue)", tone: .good)
            } else {
                self.showToast("Could not remove \(entry.repo)#\(entry.issue)", tone: .bad)
            }
            await self.refresh()
        }
    }

    public func setBlockers(_ entry: FfiQueueEntry, blockers: [UInt64]) async {
        guard let captured = service else { return }
        let gen = generation
        await performBusy("blk:\(entry.id)", generation: gen) {
            let ok = try await captured.queueSetBlockers(
                repo: entry.repo, issue: entry.issue, blockers: blockers, actor: self.actorName
            )
            guard self.isCurrentConnection(captured, generation: gen) else { return }
            if ok {
                self.showToast("Updated blockers for #\(entry.issue)", tone: .good)
            } else {
                self.showToast("Could not update blockers for #\(entry.issue)", tone: .bad)
            }
            await self.refresh()
        }
    }

    func markReady(_ row: FfiPullRow) async {
        guard let captured = service, snapshot.presentation?.pulls.contains(where: {
            $0.repo == row.repo && $0.number == row.number && $0.draft
        }) == true else { return }
        let gen = generation
        await performBusy("ready:\(row.repo)#\(row.number)", generation: gen) {
            try await captured.markPrReady(repo: row.repo, number: row.number)
            guard self.isCurrentConnection(captured, generation: gen) else { return }
            self.showToast("Ready for review", tone: .good)
            await self.refresh()
        }
    }

    public func enqueueIssue(repo: String, issue: UInt64, spike: Bool = false, timeboxSecs: UInt64? = nil, fromPr: UInt64? = nil) async {
        guard let captured = service else { return }
        let gen = generation
        await performBusy("enq:\(repo)#\(issue)", generation: gen) {
            _ = try await captured.queueAdd(
                repo: repo, issue: issue, spike: spike, spikeTimeboxSecs: timeboxSecs, actor: self.actorName, fromPr: fromPr
            )
            guard self.isCurrentConnection(captured, generation: gen) else { return }
            self.showToast("Queued \(repo)#\(issue)", tone: .good)
            await self.refresh()
        }
    }

    public func createIssue(repo: String, title: String, body: String, labels: [String], enqueue: Bool) async -> Bool {
        guard let captured = service else { return false }
        let trimmedRepo = repo.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedTitle = title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmedRepo.isEmpty, !trimmedTitle.isEmpty else { return false }
        let gen = generation
        var createdOK = false
        await performBusy("create:\(trimmedRepo)", generation: gen) {
            let created = try await captured.createIssue(
                repo: trimmedRepo, title: trimmedTitle, body: body, labels: labels, enqueue: enqueue, actor: self.actorName
            )
            guard self.isCurrentConnection(captured, generation: gen) else { return }
            createdOK = true
            self.showToast("Created \(trimmedRepo)#\(created.number)", tone: .good)
            await self.refresh()
        }
        return createdOK
    }

    public func toggleRepoPause(_ repo: FfiRepoStatus) async {
        guard let captured = service else { return }
        let gen = generation
        let nextPaused = !repo.paused
        await performBusy("repo:\(repo.name)", generation: gen) {
            let updated = try await captured.setRepoPaused(repo: repo.name, paused: nextPaused, actor: self.actorName)
            guard self.isCurrentConnection(captured, generation: gen) else { return }
            self.applyBoardState(captured.currentState())
            if updated.paused == nextPaused {
                self.showToast(nextPaused ? "Paused \(repo.name)" : "Resumed \(repo.name)", tone: .good)
            } else {
                self.showToast(
                    nextPaused ? "Could not pause \(repo.name)" : "Could not resume \(repo.name)",
                    tone: .bad
                )
            }
            await self.refresh()
        }
    }

    public func drive(repo: String? = nil) async {
        guard let captured = service else { return }
        let gen = generation
        await performBusy("drive:\(repo ?? "all")", generation: gen) {
            let reports = try await captured.drive(repo: repo)
            guard self.isCurrentConnection(captured, generation: gen) else { return }
            let actions = reports.reduce(0) { $0 + $1.actions.count }
            let target = repo ?? repoFilterLabel(filter: .all)
            self.showToast("Drive \(target): \(actions) action(s)", tone: .good)
            await self.refresh()
        }
    }

    public func stopLane(_ lane: FfiLaneInfo, run: FfiRunBinding? = nil) async {
        guard let captured = service else { return }
        let gen = generation
        let bound = run ?? runBindLane(lane: lane)
        await performBusy("lane-stop:\(lane.name)", generation: gen) {
            let result = try await captured.laneControlBound(run: bound, kill: false, actor: self.actorName)
            guard self.isCurrentConnection(captured, generation: gen) else { return }
            if result.ok {
                self.showToast("Stop sent to \(lane.name)", tone: .neutral)
            } else {
                self.showToast("Could not stop \(lane.name)", tone: .bad)
            }
            await self.refresh()
        }
    }

    public func killLane(_ lane: FfiLaneInfo, run: FfiRunBinding? = nil) async {
        guard let captured = service else { return }
        let gen = generation
        let bound = run ?? runBindLane(lane: lane)
        await performBusy("lane-kill:\(lane.name)", generation: gen) {
            let result = try await captured.laneControlBound(run: bound, kill: true, actor: self.actorName)
            guard self.isCurrentConnection(captured, generation: gen) else { return }
            if result.ok {
                self.showToast("Killed \(lane.name)", tone: .neutral)
            } else {
                self.showToast("Could not kill \(lane.name)", tone: .bad)
            }
            await self.refresh()
        }
    }

    public func fetchLaneTail(name: String, lines: UInt32 = 140) async throws -> FfiLaneTail {
        guard let captured = service else {
            throw FfiError.Local(message: "Not connected to a Drover server")
        }
        return try await captured.laneTail(name: name, lines: lines)
    }

    public func fetchPrDiff(repo: String, number: UInt64) async throws -> String {
        guard let captured = service else {
            throw FfiError.Local(message: "Not connected to a Drover server")
        }
        return try await captured.prDiff(repo: repo, number: number)
    }

    public func fetchRepoPrs(repo: String, open: Bool = false) async throws -> [FfiHostPr] {
        guard let captured = service else { return [] }
        return try await captured.repoPrs(repo: repo, open: open)
    }

    /// Loads older events without a tap when the current filter shows too few, or the reader is near the end.
    public func loadOlderEventsIfNeeded(nearEnd: Bool) async {
        let shown = filteredEvents.count
        guard wantsOlderEvents(shown: shown, nearEnd: nearEnd) else { return }
        // A full cache would drop newer rows of this list to make room, so past it only a tap loads more.
        guard shown < Int(eventsScreenful()) || pagedEvents.count < maxPagedEvents else { return }
        await loadOlderEvents()
    }

    /// Loads about a screenful of older matches. The shared `EventLoader` picks each page and when to stop.
    public func loadOlderEvents() async {
        guard let captured = service, !isLoadingOlderEvents else { return }
        let gen = generation
        let historyEpoch = eventHistoryEpoch
        olderEventsRequestToken &+= 1
        let requestToken = olderEventsRequestToken
        let filter = eventsFilter
        let oldest = coverageFloor(for: filter)
        let loader = EventLoader(
            view: filter.view,
            group: filter.group,
            search: filter.search,
            beforeSeq: oldest,
            page: UInt32(min(Int(eventsScreenful()), maxPagedEvents))
        )
        isLoadingOlderEvents = true
        eventsEnd = .more
        inFlightOlderEvents = InFlightOlderEventsRequest(token: requestToken, generation: gen, filter: filter)
        defer {
            if generation == gen, inFlightOlderEvents?.token == requestToken {
                inFlightOlderEvents = nil
                isLoadingOlderEvents = false
            }
        }
        func isCurrent() -> Bool {
            isCurrentConnection(captured, generation: gen) && eventHistoryEpoch == historyEpoch
                && inFlightOlderEvents?.token == requestToken
        }
        do {
            if !filter.search.isEmpty {
                try await Task.sleep(for: .milliseconds(eventsSearchPauseMs()))
            }
            while isCurrent(), let request = loader.request() {
                let page = try await captured.events(
                    repo: request.repo,
                    limit: request.limit,
                    beforeSeq: request.beforeSeq,
                    kinds: request.kinds
                )
                guard isCurrent() else { return }
                keepOlderEvents(loader.accept(page: page), readTo: loader.cursor(), from: oldest, filter: filter)
                if inFlightOlderEvents?.lostCoverage == true { return }
            }
            if isCurrent() { eventsEnd = loader.end() ?? .more }
        } catch {
            guard isCurrent() else { return }
            eventsEnd = .failed
            showToast(error.localizedDescription, tone: .bad, cause: .boardRead)
        }
    }

    private func keepOlderEvents(
        _ events: [FfiEventRecord], readTo cursor: Int64?, from oldest: Int64?, filter: EventsFilterKey
    ) {
        for ev in events {
            pagedEventOrder &+= 1
            pagedEvents[ev.seq] = PagedEventEntry(event: ev, order: pagedEventOrder)
        }
        if inFlightOlderEvents?.lostCoverage != true, let cursor {
            eventCursors[filter] = min(eventCursors[filter] ?? cursor, cursor)
            if filter.isEverything {
                if let existing = unfilteredCoverageOldestSeq {
                    unfilteredCoverageOldestSeq = min(existing, cursor)
                } else if oldest == liveWindowOldestSeq {
                    unfilteredCoverageOldestSeq = cursor
                }
            }
        }
        trimPagedEventsIfNeeded(activeFilter: filter)
    }

    public func runOp(_ op: FleetOpKind, repo: String? = nil) async {
        guard let captured = service else { return }
        let gen = generation
        await performBusy("op:\(op.rawValue)", generation: gen) {
            let json = try await captured.runOp(op, repo: repo, force: nil)
            guard self.isCurrentConnection(captured, generation: gen) else { return }
            let ok = Formatting.opsResponseSucceeded(json)
            self.showToast(
                Formatting.summarizeOpsResponse(label: op.label, json: json),
                tone: ok ? .good : .bad
            )
            await self.refresh()
        }
    }

    public func runJob(_ job: FfiJobRecord) async {
        guard let captured = service else { return }
        let key = job.id
        guard !runningJobKeys.contains(key) else { return }
        let gen = generation
        runningJobKeys.insert(key)
        defer {
            if generation == gen {
                runningJobKeys.remove(key)
            }
        }
        do {
            let json = try await captured.runJob(repo: job.repo, job: job.job, force: true)
            guard isCurrentConnection(captured, generation: gen) else { return }
            let ok = Formatting.opsResponseSucceeded(json)
            showToast(
                ok ? "Started \(job.repo)/\(job.job)" : Formatting.summarizeOpsResponse(label: job.job, json: json),
                tone: ok ? .good : .bad
            )
            await refresh()
        } catch let err as FfiError {
            guard generation == gen else { return }
            if case .Http(let status, _) = err {
                if status == 409 {
                    showToast("\(job.repo)/\(job.job) is already running", tone: .neutral)
                    await refresh()
                    return
                }
                if status == 404 || status == 405 || status == 501 {
                    showToast("Single-job run is not available on this Drover server yet", tone: .bad)
                    return
                }
            }
            showToast("Run \(job.job) failed: \(err.localizedDescription)", tone: .bad)
        } catch {
            guard generation == gen else { return }
            showToast("Run \(job.job) failed: \(error.localizedDescription)", tone: .bad)
        }
    }

    public func jumpToLane(named name: String) {
        if let lane = snapshot.lanes.first(where: { $0.name == name }) {
            selectedEvent = nil
            selectedQueueItem = nil
            selectedJob = nil
            selectedTab = .lanes
            selectedLane = lane
        } else {
            showToast("Lane \(name) is no longer active", tone: .neutral)
        }
    }

    public func dismissToast() {
        toastTimer?.cancel()
        toastTimer = nil
        toast = nil
    }

    /// Shows a toast for the shared timeout of its tone, replacing the current one and its timer.
    public func showToast(_ text: String, tone: Tone = .neutral, cause: FfiToastCause = .notice) {
        toastTimer?.cancel()
        lastToastID &+= 1
        let id = lastToastID
        toast = ToastNotice(id: id, text: text, tone: tone, cause: cause)
        let timeout = Duration.milliseconds(toastTimeoutMs(tone: tone.shared))
        let sleep = toastSleep
        toastTimer = Task { [weak self] in
            guard (try? await sleep(timeout)) != nil, !Task.isCancelled, self?.toast?.id == id else { return }
            self?.dismissToast()
        }
    }

    /// Changes the Home Screen icon and says why when the system refuses.
    public func chooseAppIcon(_ choice: AppIconChoice) async {
        do {
            try await appIcon.choose(choice)
        } catch {
            showToast(error.localizedDescription, tone: .bad)
        }
    }

    private func clearRecoveredToast() {
        guard let toast,
            toastClearsOnRecovery(
                cause: toast.cause, connection: boardState.connection, stale: boardState.stale,
                failed: boardState.lastError != nil
            )
        else { return }
        dismissToast()
    }

    func performBusy(_ id: String, generation gen: UInt64, work: () async throws -> Void) async {
        guard busyIDs.insert(id).inserted else { return }
        defer { if generation == gen { busyIDs.remove(id) } }
        do {
            try await work()
        } catch {
            guard generation == gen else { return }
            showToast(error.localizedDescription, tone: .bad)
        }
    }

    private static func flagValue(_ flag: String, in arguments: [String]) -> String? {
        guard let idx = arguments.firstIndex(of: flag), arguments.indices.contains(idx + 1) else { return nil }
        let value = arguments[idx + 1]
        return value.hasPrefix("-") ? nil : value
    }

    private static func trimmedNonEmpty(_ value: String?) -> String? {
        guard let value else { return nil }
        let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }
}
