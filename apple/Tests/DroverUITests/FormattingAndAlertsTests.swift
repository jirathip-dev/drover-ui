// Unit tests for pure Formatting helpers, all 16 colour schemes, and de-duplicated NotificationCoordinator alerts.
import DroverFFI
import DroverUI
import Foundation
import Testing
import UserNotifications

final class RecordingNotificationDispatcher: NotificationDispatcher, @unchecked Sendable {
    struct Delivered: Equatable, Sendable {
        let id: String
        let title: String
        let subtitle: String?
        let body: String
    }

    private let lock = NSLock()
    private var status: NotificationPermission
    private var grantOnRequest: Bool
    private var items: [Delivered] = []
    private var delegateInstalls = 0

    init(status: NotificationPermission = .notDetermined, grantOnRequest: Bool = true) {
        self.status = status
        self.grantOnRequest = grantOnRequest
    }

    func installForegroundDelegate() async {
        lock.withLock { delegateInstalls += 1 }
    }

    func authorizationStatus() async -> NotificationPermission {
        lock.withLock { status }
    }

    func requestAuthorization() async throws -> Bool {
        lock.withLock {
            if grantOnRequest { status = .authorized } else { status = .denied }
            return grantOnRequest
        }
    }

    func deliver(id: String, title: String, subtitle: String?, body: String) async {
        lock.withLock {
            items.append(Delivered(id: id, title: title, subtitle: subtitle, body: body))
        }
    }

    func delivered() -> [Delivered] {
        lock.withLock { items }
    }

    func installCount() -> Int {
        lock.withLock { delegateInstalls }
    }
}

@Test func allSixteenWebColorSchemesAndFivePacksAreAvailable() {
    #expect(SchemeID.allCases.count == 16)
    #expect(PackID.allCases.count == 5)
    for scheme in SchemeID.allCases {
        #expect(!scheme.label.isEmpty)
        let look = Look(scheme: scheme, mode: .modern, pack: .farm)
        #expect(look.preferredColorScheme == (scheme.palette.dark ? .dark : .light))
    }
}

@Test func formattingComputesAgesCountdownsPaceBlockersAndDiffStats() {
    let now: Int64 = 1_797_753_600
    #expect(Formatting.relativeAge(from: now - 42, now: now) == "42s")
    #expect(Formatting.relativeAge(from: now - 300, now: now) == "5m")
    #expect(Formatting.relativeAge(from: now - 7_200, now: now) == "2h")
    #expect(Formatting.relativeAge(from: now - 172_800, now: now) == "2d")

    #expect(Formatting.resetCountdown(resetsAt: UInt64(now + 7_500), now: now) == "in 2h 5m")
    #expect(Formatting.resetCountdown(resetsAt: UInt64(now - 10), now: now) == "resetting")

    let win5h = FfiUsageWindow(label: "5h", usedPct: 40, resetsAt: UInt64(now + 9_000))
    let pace = Formatting.paceLeftFraction(window: win5h, now: now)
    #expect(pace != nil && abs((pace ?? 0) - 0.5) < 0.01)

    #expect(Formatting.formatBytes(512) == "512 B")
    #expect(Formatting.formatBytes(642_000_000).contains("MB"))
    #expect(Formatting.parseBlockers("#49, 50 49 #51", excluding: 51) == [49, 50])

    let diff = ParsedDiff.parse(FixtureData.samplePrDiff)
    #expect(diff.filesChanged == 1)
    #expect(diff.additions > 0)
    #expect(diff.deletions == 0)
}

@Test func eventAndAskParsersExtractStructuredFields() {
    let ev = FixtureData.sampleEvents[0]
    let parsed = ParsedEventData.parse(ev.dataJson)
    #expect(parsed.verdict == "PASS")
    #expect(parsed.verdictTone == .good)
    #expect(parsed.prNumber == 67)
    #expect(parsed.lane == "drover-ui-51-impl")
    #expect(parsed.gates.count == 3)

    let ask = FixtureData.sampleAsks[0]
    let parsedAsk = ParsedAsk.parse(ask.question)
    #expect(parsedAsk.openQuestions.count == 2)
    #expect(parsedAsk.spec?.contains("DroverFFI") == true)
}

@Test @MainActor func notificationCoordinatorPrimesFirstSnapshotAndAlertsOnlyNewAsks() async {
    let dispatcher = RecordingNotificationDispatcher()
    let coordinator = NotificationCoordinator(dispatcher: dispatcher)
    let granted = await coordinator.enableAlerts()
    #expect(granted)
    #expect(coordinator.permission == .authorized)

    let settings = AlertSettings(enabled: true, ownerAsks: true, rateLimits: true, merges: true, checkFailures: true)
    await coordinator.process(state: FixtureData.initialState, settings: settings)
    #expect(dispatcher.delivered().isEmpty)

    let newAsk = FfiAskRecord(
        id: "ask-99", repo: "drover-ui", issue: 99, kind: "approval",
        question: "Ship TestFlight build?", options: ["Ship"], status: "open",
        answer: nil, answeredBy: nil, createdAt: FixtureData.now, answeredAt: nil, images: []
    )
    let snap = FixtureData.initialState.snapshot
    let updated = FfiBoardState(
        revision: 1,
        connection: .live,
        snapshot: FfiBoardSnapshot(
            fetchedAt: snap.fetchedAt, status: snap.status, stats: snap.stats,
            queue: snap.queue, recentDone: snap.recentDone, doneHours: snap.doneHours,
            lanes: snap.lanes, asks: snap.asks + [newAsk], events: snap.events,
            issues: snap.issues, setup: snap.setup, jobs: snap.jobs
        ),
        stale: false, refreshNeeded: false, lastError: nil, sseReconnects: 0, lastEventId: "ev-43"
    )
    await coordinator.process(state: updated, settings: settings)
    await coordinator.process(state: updated, settings: settings)

    let sent = dispatcher.delivered()
    #expect(sent.count == 1)
    #expect(sent[0].id == "drover-ask-ask-99")
    #expect(sent[0].title.contains("drover-ui#99"))
}

private func makeBoardState(
    accounts: [FfiAccountSummary]? = nil,
    asks: [FfiAskRecord]? = nil,
    events: [FfiEventRecord]? = nil,
    revision: UInt64 = 1
) -> FfiBoardState {
    let base = FixtureData.initialState.snapshot
    let baseStatus = base.status!
    let status = FfiStatusSnapshot(
        now: baseStatus.now,
        heavy: baseStatus.heavy,
        heavyInFlight: baseStatus.heavyInFlight,
        heavyCap: baseStatus.heavyCap,
        repos: baseStatus.repos,
        activeLanes: baseStatus.activeLanes,
        openAsks: asks ?? baseStatus.openAsks,
        recentEvents: events ?? baseStatus.recentEvents,
        recentDone: baseStatus.recentDone,
        accounts: accounts ?? baseStatus.accounts
    )
    return FfiBoardState(
        revision: revision,
        connection: .live,
        snapshot: FfiBoardSnapshot(
            fetchedAt: base.fetchedAt,
            status: status,
            stats: base.stats,
            queue: base.queue,
            recentDone: base.recentDone,
            doneHours: base.doneHours,
            lanes: base.lanes,
            asks: asks ?? base.asks,
            events: events ?? base.events,
            issues: base.issues,
            setup: base.setup,
            jobs: base.jobs
        ),
        stale: false,
        refreshNeeded: false,
        lastError: nil,
        sseReconnects: 0,
        lastEventId: "ev-test"
    )
}

private func makeAccountGroup(provider: String, name: String, limited: Bool) -> FfiAccountSummary {
    FfiAccountSummary(
        provider: provider,
        active: name,
        rotation: [name],
        accounts: [
            FfiAccountInfo(
                name: name,
                state: limited ? "limited" : "active",
                limitedUntil: limited ? UInt64(FixtureData.now + 1_800) : nil,
                maxUsedPct: limited ? 100 : 25,
                leftPct: limited ? 0 : 75,
                windows: [],
                ending: false,
                runs: 1
            )
        ]
    )
}

@Test @MainActor func notificationCoordinatorAlertsOnRateLimitsAndReAlertsAfterRecovery() async {
    let dispatcher = RecordingNotificationDispatcher(status: .authorized)
    let coordinator = NotificationCoordinator(dispatcher: dispatcher)
    let settings = AlertSettings(enabled: true, ownerAsks: true, rateLimits: true, merges: true, checkFailures: true)

    let initial = makeBoardState(accounts: [
        makeAccountGroup(provider: "claude", name: "claude-pro-1", limited: false),
        makeAccountGroup(provider: "codex", name: "openai-team-1", limited: true),
    ])
    await coordinator.process(state: initial, settings: settings)
    #expect(dispatcher.delivered().isEmpty)

    // Newly limited account alerts once; already-limited account does not re-alert.
    let claudeLimited = makeBoardState(accounts: [
        makeAccountGroup(provider: "claude", name: "claude-pro-1", limited: true),
        makeAccountGroup(provider: "codex", name: "openai-team-1", limited: true),
    ])
    await coordinator.process(state: claudeLimited, settings: settings)
    await coordinator.process(state: claudeLimited, settings: settings)
    #expect(dispatcher.delivered().map(\.id) == ["drover-limit-claude/claude-pro-1"])

    // Both accounts recover — no alert, and seenLimitedAccounts clears them.
    let recovered = makeBoardState(accounts: [
        makeAccountGroup(provider: "claude", name: "claude-pro-1", limited: false),
        makeAccountGroup(provider: "codex", name: "openai-team-1", limited: false),
    ])
    await coordinator.process(state: recovered, settings: settings)
    #expect(dispatcher.delivered().count == 1)

    // Subsequent rate limits on the recovered accounts must alert again.
    await coordinator.process(state: claudeLimited, settings: settings)
    #expect(
        dispatcher.delivered().map(\.id) == [
            "drover-limit-claude/claude-pro-1",
            "drover-limit-claude/claude-pro-1",
            "drover-limit-codex/openai-team-1",
        ]
    )
}

@Test @MainActor func notificationCoordinatorResetPrimesNewServerAndAllowsReusedEventSeqs() async throws {
    let dispatcher = RecordingNotificationDispatcher(status: .authorized)
    let coordinator = NotificationCoordinator(dispatcher: dispatcher)
    let settings = AlertSettings(enabled: true, ownerAsks: true, rateLimits: true, merges: true, checkFailures: true)

    let serverAInitial = makeBoardState(accounts: [], asks: [], events: [
        FfiEventRecord(
            seq: 49, ts: FixtureData.now - 120, repo: "server-a", issue: 1,
            kind: "merged", actor: "drover", dataJson: #"{"summary":"Merged #1"}"#
        )
    ])
    await coordinator.process(state: serverAInitial, settings: settings)
    #expect(dispatcher.delivered().isEmpty)

    let serverANext = makeBoardState(accounts: [], asks: [], events: [
        FfiEventRecord(
            seq: 50, ts: FixtureData.now - 60, repo: "server-a", issue: 2,
            kind: "merged", actor: "drover", dataJson: #"{"summary":"Merged #2"}"#
        ),
        serverAInitial.snapshot.events[0],
    ])
    await coordinator.process(state: serverANext, settings: settings)
    #expect(dispatcher.delivered().map(\.id) == ["drover-ev-50"])

    // Switching servers resets seen state so Server B's existing asks/limits/events (seqs 42, 41, 40) prime silently.
    coordinator.reset()
    await coordinator.process(state: FixtureData.initialState, settings: settings)
    #expect(dispatcher.delivered().count == 1)

    // A new event on Server B reusing seq 50 (previously seen on Server A) must still alert after reset.
    let serverBNewMerge = FfiEventRecord(
        seq: 50, ts: FixtureData.now, repo: "server-b", issue: 77,
        kind: "merged", actor: "drover", dataJson: #"{"summary":"Merged #77 on server B"}"#
    )
    let serverBNext = makeBoardState(
        accounts: FixtureData.sampleAccounts,
        asks: FixtureData.sampleAsks,
        events: [serverBNewMerge] + FixtureData.sampleEvents
    )
    await coordinator.process(state: serverBNext, settings: settings)
    let sent = dispatcher.delivered()
    try #require(sent.count == 2)
    #expect(sent[1].id == "drover-ev-50")
    #expect(sent[1].title.contains("server-b#77"))
}

@Test @MainActor func boardModelServerSwitchAndDisconnectResetNotificationsWithoutSpuriousAlerts() async {
    let dispatcher = RecordingNotificationDispatcher(status: .authorized)
    let coordinator = NotificationCoordinator(dispatcher: dispatcher)
    var prefs = UserPreferences()
    prefs.alerts = AlertSettings(enabled: true, ownerAsks: true, rateLimits: true, merges: true, checkFailures: true)

    let emptyServerState = makeBoardState(accounts: [], asks: [], events: [])
    let model = BoardModel(
        service: FixtureBoardService(state: emptyServerState),
        isDemoMode: false,
        credentials: MemoryCredentials(),
        preferencesStore: MemoryPreferences(initial: prefs),
        notifications: coordinator
    )

    // Prime on the initial server.
    await model.start()
    #expect(dispatcher.delivered().isEmpty)

    // Switching to demo fixtures (which contain open asks, a limited account, and a merged event)
    // must prime silently rather than firing alerts for pre-existing items.
    await model.useDemoFixtures()
    #expect(dispatcher.delivered().isEmpty)

    // Disconnecting and re-entering demo mode must also prime silently.
    model.disconnect()
    await model.useDemoFixtures()
    #expect(dispatcher.delivered().isEmpty)
}

@Test @MainActor func foregroundNotificationDelegatePresentsAlertsAndCoordinatorInstallsIt() async {
    let delegate = ForegroundNotificationDelegate.shared
    #expect(ForegroundNotificationDelegate.foregroundOptions.contains(.banner))
    #expect(ForegroundNotificationDelegate.foregroundOptions.contains(.list))
    #expect(ForegroundNotificationDelegate.foregroundOptions.contains(.sound))
    #expect(
        delegate.responds(
            to: #selector(
                UNUserNotificationCenterDelegate.userNotificationCenter(_:willPresent:withCompletionHandler:)
            )
        )
    )

    let dispatcher = RecordingNotificationDispatcher(status: .notDetermined)
    let coordinator = NotificationCoordinator(dispatcher: dispatcher)
    await coordinator.refreshPermission()
    _ = await coordinator.enableAlerts()
    await coordinator.sendTestNotification()
    #expect(dispatcher.installCount() == 3)
    #expect(dispatcher.delivered().count == 1)
}

@Test @MainActor func notificationCoordinatorDefersRateLimitPrimingUntilStatusArrives() async {
    let dispatcher = RecordingNotificationDispatcher(status: .authorized)
    let coordinator = NotificationCoordinator(dispatcher: dispatcher)
    let settings = AlertSettings(enabled: true, ownerAsks: true, rateLimits: true, merges: true, checkFailures: true)

    // First snapshot arrives with no status payload yet (nil status -> empty limited list).
    let base = FixtureData.initialState.snapshot
    let noStatusState = FfiBoardState(
        revision: 1,
        connection: .live,
        snapshot: FfiBoardSnapshot(
            fetchedAt: base.fetchedAt,
            status: nil,
            stats: base.stats,
            queue: base.queue,
            recentDone: base.recentDone,
            doneHours: base.doneHours,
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
        lastEventId: "ev-0"
    )
    await coordinator.process(state: noStatusState, settings: settings)
    #expect(dispatcher.delivered().isEmpty)

    // First status payload arrives with an already-limited account: must prime silently without firing alerts.
    let firstStatus = makeBoardState(accounts: [
        makeAccountGroup(provider: "claude", name: "claude-pro-1", limited: false),
        makeAccountGroup(provider: "codex", name: "openai-team-1", limited: true),
    ])
    await coordinator.process(state: firstStatus, settings: settings)
    #expect(dispatcher.delivered().isEmpty)

    // Subsequent snapshot where another account newly hits a rate limit must alert only for the new limit.
    let newLimit = makeBoardState(accounts: [
        makeAccountGroup(provider: "claude", name: "claude-pro-1", limited: true),
        makeAccountGroup(provider: "codex", name: "openai-team-1", limited: true),
    ])
    await coordinator.process(state: newLimit, settings: settings)
    #expect(dispatcher.delivered().map(\.id) == ["drover-limit-claude/claude-pro-1"])

    // After reset, an unfetched `.empty` placeholder must not consume priming before the first real snapshot.
    coordinator.reset()
    await coordinator.process(state: .empty, settings: settings)
    await coordinator.process(state: FixtureData.initialState, settings: settings)
    #expect(dispatcher.delivered().count == 1)
}

@Test @MainActor func notificationCoordinatorResetsEventDeduplicationOnRewindAndEmptyHistory() async {
    let dispatcher = RecordingNotificationDispatcher(status: .authorized)
    let coordinator = NotificationCoordinator(dispatcher: dispatcher)
    let settings = AlertSettings(enabled: true, ownerAsks: true, rateLimits: true, merges: true, checkFailures: true)
    let openAsk = FixtureData.sampleAsks[0]

    func makeMerged(_ seq: Int64, issue: UInt64) -> FfiEventRecord {
        FfiEventRecord(
            seq: seq, ts: FixtureData.now + seq, repo: "drover-ui", issue: issue,
            kind: "merged", actor: "drover", dataJson: #"{"summary":"Merged \#(issue)"}"#
        )
    }

    func makeFailure(_ seq: Int64, issue: UInt64) -> FfiEventRecord {
        FfiEventRecord(
            seq: seq, ts: FixtureData.now + seq, repo: "drover-ui", issue: issue,
            kind: "checks-failed", actor: "drover", dataJson: #"{"error":"clippy failed"}"#
        )
    }

    // Prime on seqs 1...10 with an existing open ask.
    let initialEvents = (1...10).reversed().map { makeMerged(Int64($0), issue: UInt64($0)) }
    await coordinator.process(
        state: makeBoardState(accounts: [], asks: [openAsk], events: initialEvents),
        settings: settings
    )
    #expect(dispatcher.delivered().isEmpty)

    // Normal advance to seq 11 alerts once.
    await coordinator.process(
        state: makeBoardState(accounts: [], asks: [openAsk], events: [makeMerged(11, issue: 11)] + initialEvents),
        settings: settings
    )
    #expect(dispatcher.delivered().map(\.id) == ["drover-ev-11"])

    // Overlapping rewind (1...11 -> 1...2): reused seq 2 must alert, while the existing open ask must not re-alert.
    let rewoundEvents = [makeMerged(2, issue: 202), makeMerged(1, issue: 201)]
    let rewoundState = makeBoardState(accounts: [], asks: [openAsk], events: rewoundEvents)
    await coordinator.process(state: rewoundState, settings: settings)
    await coordinator.process(state: rewoundState, settings: settings)
    #expect(dispatcher.delivered().map(\.id) == ["drover-ev-11", "drover-ev-2", "drover-ev-1"])

    // History cleared to empty, then reused seq 2 arrives as a check failure: must alert without re-alerting the ask.
    await coordinator.process(
        state: makeBoardState(accounts: [], asks: [openAsk], events: []),
        settings: settings
    )
    #expect(coordinator.seenEventSeqCount == 0)

    let afterClear = makeBoardState(accounts: [], asks: [openAsk], events: [makeFailure(2, issue: 302)])
    await coordinator.process(state: afterClear, settings: settings)
    await coordinator.process(state: afterClear, settings: settings)
    #expect(
        dispatcher.delivered().map(\.id) == [
            "drover-ev-11",
            "drover-ev-2",
            "drover-ev-1",
            "drover-ev-2",
        ]
    )
}

@Test @MainActor func notificationCoordinatorBoundsSeenEventRetentionWithoutSpuriousRealerts() async {
    let dispatcher = RecordingNotificationDispatcher(status: .authorized)
    let coordinator = NotificationCoordinator(dispatcher: dispatcher, maxSeenEventSeqs: 3)
    let settings = AlertSettings(enabled: true, ownerAsks: true, rateLimits: true, merges: true, checkFailures: true)

    func makeMerged(_ seq: Int64) -> FfiEventRecord {
        FfiEventRecord(
            seq: seq, ts: FixtureData.now + seq, repo: "drover-ui", issue: UInt64(seq),
            kind: "merged", actor: "drover", dataJson: #"{"summary":"Merged \#(seq)"}"#
        )
    }

    // Priming with 5 events under cap 3 keeps only the 3 newest seqs and tracks evicted floor.
    let initial = (1...5).reversed().map { makeMerged(Int64($0)) }
    let initialState = makeBoardState(accounts: [], asks: [], events: initial)
    await coordinator.process(state: initialState, settings: settings)
    #expect(coordinator.seenEventSeqCount == 3)
    #expect(dispatcher.delivered().isEmpty)

    // Re-processing the same window (including evicted seqs 1 and 2) must not spuriously re-alert.
    await coordinator.process(state: initialState, settings: settings)
    #expect(dispatcher.delivered().isEmpty)

    // Advancing through seqs 6...10 alerts once each while keeping retention strictly <= 3.
    var rolling = initial
    for seq in Int64(6)...Int64(10) {
        rolling.insert(makeMerged(seq), at: 0)
        await coordinator.process(
            state: makeBoardState(accounts: [], asks: [], events: Array(rolling.prefix(5))),
            settings: settings
        )
        #expect(coordinator.seenEventSeqCount <= 3)
    }
    #expect(
        dispatcher.delivered().map(\.id) == [
            "drover-ev-6",
            "drover-ev-7",
            "drover-ev-8",
            "drover-ev-9",
            "drover-ev-10",
        ]
    )

    // Re-processing the sliding window including evicted seqs 6 and 7 must not duplicate alerts.
    await coordinator.process(
        state: makeBoardState(accounts: [], asks: [], events: Array(rolling.prefix(5))),
        settings: settings
    )
    #expect(dispatcher.delivered().count == 5)

    // After a daemon rewind back to seq 1 (previously below the evicted floor), seq 1 must alert again.
    await coordinator.process(
        state: makeBoardState(accounts: [], asks: [], events: [makeMerged(1)]),
        settings: settings
    )
    #expect(dispatcher.delivered().last?.id == "drover-ev-1")
    #expect(coordinator.seenEventSeqCount == 1)
}

@Test func parsedDiffCountsRemovedSqlCommentsAndAddedPlusLinesInsideHunks() {
    let diff = """
        diff --git a/schema.sql b/schema.sql
        index 1111111..2222222 100644
        --- a/schema.sql
        +++ b/schema.sql
        @@ -1,4 +1,4 @@
         BEGIN;
        --- drop legacy index
        -DROP INDEX old_idx;
        +++ create new index
        +CREATE INDEX new_idx ON items(id);
         COMMIT;
        """
    let parsed = ParsedDiff.parse(diff)
    #expect(parsed.filesChanged == 1)
    #expect(parsed.deletions == 2)
    #expect(parsed.additions == 2)
    #expect(parsed.lines.first(where: { $0.text == "--- a/schema.sql" })?.kind == .meta)
    #expect(parsed.lines.first(where: { $0.text == "+++ b/schema.sql" })?.kind == .meta)
    #expect(parsed.lines.first(where: { $0.text == "--- drop legacy index" })?.kind == .removed)
    #expect(parsed.lines.first(where: { $0.text == "+++ create new index" })?.kind == .added)
}

@Test func jsonNumbersZeroAndOneAreNotMisreadAsBooleansInEventsGatesOrOpsToasts() {
    let raw = #"""
        {
            "summary": "Round 1 completed",
            "pr": true,
            "round": 1,
            "attempts": 0,
            "cached": true,
            "dry_run": false,
            "gates": {
                "rust/clippy": true,
                "rust/test": false,
                "ui/checks": "pass",
                "warnings": 0,
                "errors": 1
            }
        }
        """#
    let parsed = ParsedEventData.parse(raw)
    let factsByKey = Dictionary(uniqueKeysWithValues: parsed.facts.map { ($0.key, $0.value) })
    #expect(factsByKey["round"] == "1")
    #expect(factsByKey["attempts"] == "0")
    #expect(factsByKey["cached"] == "true")
    #expect(factsByKey["dry_run"] == "false")
    #expect(parsed.prNumber == nil)

    let gatesByName = Dictionary(uniqueKeysWithValues: parsed.gates.map { ($0.name, $0.status) })
    #expect(gatesByName == ["rust/clippy": "pass", "rust/test": "fail", "ui/checks": "pass"])
    #expect(gatesByName["warnings"] == nil)
    #expect(gatesByName["errors"] == nil)

    let arrayChecks = ParsedEventData.parse(
        #"{"checks":[{"name":"clippy","ok":true},{"name":"fmt","ok":false},{"name":"count","ok":1},{"name":"zero","ok":0}]}"#
    )
    #expect(arrayChecks.gates.map { "\($0.name)=\($0.status)" } == ["clippy=pass", "fmt=fail"])

    let opsToast = Formatting.summarizeOpsResponse(
        label: "Mirror Sync",
        json: #"{"ok":true,"forced":false,"rebuilt":true,"synced":1,"drift":0}"#
    )
    #expect(opsToast.contains("forced=false"))
    #expect(opsToast.contains("rebuilt=true"))
    #expect(opsToast.contains("synced=1"))
    #expect(opsToast.contains("drift=0"))
}

@Test func verdictToneChecksFailureWordsBeforePositiveWordsAndAvoidsSubstringOkMatches() {
    func eventTone(_ verdict: String) -> Tone {
        ParsedEventData.parse(#"{"verdict":"\#(verdict)"}"#).verdictTone
    }

    let expected: [(String, Tone)] = [
        ("broken build", .bad),
        ("not ok", .bad),
        ("not approved", .bad),
        ("disapproved", .bad),
        ("disapprove", .bad),
        ("unapproved", .bad),
        ("CHANGES_REQUESTED", .bad),
        ("FAIL", .bad),
        ("BLOCKED", .bad),
        ("token expired", .warn),
        ("PASS", .good),
        ("ok", .good),
        ("all ok", .good),
        ("LGTM", .good),
        ("APPROVED", .good),
    ]
    for (verdict, tone) in expected {
        #expect(Formatting.verdictTone(verdict) == tone)
        #expect(eventTone(verdict) == tone)
    }
    #expect(Formatting.verdictTone(nil) == .neutral)
    #expect(Formatting.verdictTone("") == .neutral)
    #expect(Formatting.verdictTone("   ") == .neutral)
}

@Test func workflowStepperUsesSharedVerdictClassifierForActiveStage() throws {
    func reviewEntry(verdict: String?) -> FfiQueueEntry {
        FfiQueueEntry(
            repo: "drover-ui",
            issue: 51,
            position: 0,
            stage: .review,
            round: 2,
            blockedBy: [],
            lane: "drover-ui-51-review",
            prNumber: 68,
            prUrl: nil,
            issueUrl: nil,
            title: "Test issue",
            headSha: "abc1234",
            failedHeads: [],
            lastVerdict: verdict,
            waiting: nil,
            updatedAt: FixtureData.now,
            isSpike: false
        )
    }

    for badVerdict in ["not approved", "disapproved", "CHANGES_REQUESTED", "FAIL"] {
        let reviewStep = try #require(
            WorkflowStepper.steps(for: reviewEntry(verdict: badVerdict)).first(where: { $0.id == "review" })
        )
        #expect(reviewStep.state == .failed)
    }
    for goodVerdict in ["PASS", "APPROVED"] {
        let reviewStep = try #require(
            WorkflowStepper.steps(for: reviewEntry(verdict: goodVerdict)).first(where: { $0.id == "review" })
        )
        #expect(reviewStep.state == .active)
    }
}

@Test func opsResponseHelpersDetectExplicitFailureAndFormatErrorSummary() {
    #expect(Formatting.opsResponseSucceeded(#"{"ok":true,"pruned":2}"#))
    #expect(Formatting.opsResponseSucceeded(#"{"pruned":2}"#))
    #expect(!Formatting.opsResponseSucceeded(#"{"ok":false}"#))
    #expect(!Formatting.opsResponseSucceeded(#"{"ok":false,"error":"busy"}"#))
    #expect(Formatting.summarizeOpsResponse(label: "Housekeep", json: #"{"ok":false}"#) == "Housekeep failed")
    #expect(
        Formatting.summarizeOpsResponse(label: "Housekeep", json: #"{"ok":false,"error":"busy"}"#)
            == "Housekeep failed: error=busy"
    )
}

private func makeJob(
    repo: String = "drover-ui",
    job: String = "perf-ratchet",
    kind: String = "ratchet",
    builtin: Bool = false,
    ratchet: Bool = true,
    enabled: Bool = true,
    repoPaused: Bool = false,
    intervalSecs: UInt64? = 86_400,
    lastRunAt: Int64? = FixtureData.now - 7_200,
    nextRunAt: Int64? = FixtureData.now + 79_200,
    due: Bool? = false,
    status: String = "ok",
    activeLane: String? = nil,
    metrics: [FfiJobMetric] = []
) -> FfiJobRecord {
    FfiJobRecord(
        repo: repo,
        job: job,
        kind: kind,
        builtin: builtin,
        ratchet: ratchet,
        enabled: enabled,
        repoPaused: repoPaused,
        intervalSecs: intervalSecs,
        lastRunAt: lastRunAt,
        nextRunAt: nextRunAt,
        due: due,
        status: status,
        activeLane: activeLane,
        skipReason: nil,
        lastSummary: nil,
        lastTail: nil,
        openIssue: nil,
        metrics: metrics
    )
}

@Test func jobFormattingCadenceAndTimingHandleRunningPausedDisabledDueAndManualStates() {
    #expect(JobFormatting.cadence(nil) == "")
    #expect(JobFormatting.cadence(0) == "")
    #expect(JobFormatting.cadence(45) == "45s")
    #expect(JobFormatting.cadence(90) == "1m30s")
    #expect(JobFormatting.cadence(1_800) == "30m")
    #expect(JobFormatting.cadence(5_400) == "1h30m")
    #expect(JobFormatting.cadence(43_200) == "12h")
    #expect(JobFormatting.cadence(86_400) == "24h")
    #expect(JobFormatting.cadence(129_600) == "1d12h")
    #expect(JobFormatting.cadence(604_800) == "7d")

    let now = FixtureData.now
    let running = JobFormatting.timing(for: makeJob(status: "running"), now: now)
    #expect(running == JobTiming(lastText: "last 2h", nextText: "running now", isDue: false))

    let disabled = JobFormatting.timing(for: makeJob(enabled: false, lastRunAt: nil), now: now)
    #expect(disabled == JobTiming(lastText: "never run", nextText: "disabled", isDue: false))

    let paused = JobFormatting.timing(for: makeJob(repoPaused: true), now: now)
    #expect(paused == JobTiming(lastText: "last 2h", nextText: "paused", isDue: false))

    let dueExplicit = JobFormatting.timing(for: makeJob(due: true), now: now)
    #expect(dueExplicit == JobTiming(lastText: "last 2h", nextText: "due now", isDue: true))

    let dueElapsed = JobFormatting.timing(for: makeJob(nextRunAt: now - 30, due: false), now: now)
    #expect(dueElapsed == JobTiming(lastText: "last 2h", nextText: "due now", isDue: true))

    let scheduledNext = JobFormatting.timing(for: makeJob(nextRunAt: now + 3_600, due: false), now: now)
    #expect(scheduledNext == JobTiming(lastText: "last 2h", nextText: "next 1h", isDue: false))

    let manual = JobFormatting.timing(for: makeJob(intervalSecs: nil, lastRunAt: nil, nextRunAt: nil, due: nil), now: now)
    #expect(manual == JobTiming(lastText: "never run", nextText: "manual", isDue: false))
}

@Test func jobFormattingReconcilesLiveAndDeadLanesAndMetricTrends() {
    let laneName = "drv-drover-ui-job-perf-ratchet"
    let liveLane = FfiLaneInfo(
        name: laneName, repo: "drover-ui", issue: nil, role: "job", state: "working",
        cwd: "/tmp/drover-ui", exit: nil, acp: "codex", account: nil, model: nil, effort: nil,
        since: FixtureData.now - 120, tokS: nil, rssBytes: nil, cpuPct: nil, branch: nil,
        prNumber: nil, isLive: true
    )
    let exitedFailLane = FfiLaneInfo(
        name: laneName, repo: "drover-ui", issue: nil, role: "job", state: "exited",
        cwd: "/tmp/drover-ui", exit: 1, acp: "codex", account: nil, model: nil, effort: nil,
        since: FixtureData.now - 600, tokS: nil, rssBytes: nil, cpuPct: nil, branch: nil,
        prNumber: nil, isLive: false
    )

    let jobWithStaleRunning = makeJob(status: "running", activeLane: laneName)
    let liveEff = JobFormatting.effectiveStatus(for: jobWithStaleRunning, lanes: [liveLane])
    #expect(liveEff == EffectiveJobStatus(status: "running", activeLane: laneName, isRunning: true))
    #expect(liveEff.tone == .accent)

    let deadEff = JobFormatting.effectiveStatus(for: jobWithStaleRunning, lanes: [exitedFailLane])
    #expect(deadEff == EffectiveJobStatus(status: "error", activeLane: nil, isRunning: false))
    #expect(deadEff.tone == .bad)

    let staleMissingLane = JobFormatting.effectiveStatus(for: jobWithStaleRunning, lanes: [])
    #expect(staleMissingLane == EffectiveJobStatus(status: "error", activeLane: nil, isRunning: false))

    let optimisticEff = JobFormatting.effectiveStatus(
        for: makeJob(status: "ok"),
        lanes: [],
        runningKeys: ["drover-ui/perf-ratchet"]
    )
    #expect(optimisticEff.isRunning)
    #expect(optimisticEff.status == "running")

    // Ratchet metric trends: lower-is-better, higher-is-better, slipped, and steady.
    let improvedLatency = JobFormatting.metricTrend(
        FfiJobMetric(name: "status-ms", value: 14, prevValue: 18, unit: "ms", better: "lower", slipped: false, history: [])
    )
    #expect(improvedLatency.tone == .good)
    #expect(improvedLatency.arrow == "↓")
    #expect(improvedLatency.label == "status-ms 14ms ↓")

    let slippedBundle = JobFormatting.metricTrend(
        FfiJobMetric(name: "bundle-kb", value: 58.5, prevValue: 55, unit: "KB", better: "lower", slipped: true, history: [])
    )
    #expect(slippedBundle.tone == .bad)
    #expect(slippedBundle.slipped)
    #expect(slippedBundle.arrow == "↑")
    #expect(slippedBundle.label == "bundle-kb 58.5KB slipped ↑")

    let improvedCoverage = JobFormatting.metricTrend(
        FfiJobMetric(name: "coverage", value: 92, prevValue: 88, unit: "%", better: "higher", slipped: false, history: [])
    )
    #expect(improvedCoverage.tone == .good)
    #expect(improvedCoverage.arrow == "↑")
    #expect(improvedCoverage.label == "coverage 92% ↑")

    let steadyLines = JobFormatting.metricTrend(
        FfiJobMetric(name: "dead-code", value: 12, prevValue: 12, unit: "lines", better: "lower", slipped: false, history: [])
    )
    #expect(steadyLines.tone == .neutral)
    #expect(steadyLines.label == "dead-code 12 lines")
}

@Test func jobFormattingGroupsJobsByActiveAndPausedReposWithCounts() {
    let grouped = JobFormatting.groupByRepo(
        jobs: FixtureData.sampleJobs,
        repos: FixtureData.initialState.snapshot.status?.repos ?? [],
        lanes: FixtureData.sampleLanes,
        runningKeys: ["drover-ui/speed-app"],
        now: FixtureData.now
    )
    #expect(grouped.active.map(\.repo) == ["drover-ui", "drover"])
    #expect(grouped.paused.map(\.repo) == ["anvil"])
    #expect(grouped.active[0].runningCount == 1)
    #expect(grouped.active[1].dueCount == 1)
    #expect(grouped.paused[0].paused)
}
