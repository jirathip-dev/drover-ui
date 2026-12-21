// Native Apple local notifications (`UserNotifications`) and foreground presentation delegate for owner asks and escalations.
import DroverFFI
import Foundation
import UserNotifications

/// Authorization status reported to Settings UI.
public enum NotificationPermission: String, Sendable, Equatable {
    case unknown
    case notDetermined
    case denied
    case authorized
    case provisional

    public var label: String {
        switch self {
        case .unknown: "Checking…"
        case .notDetermined: "Not Enabled"
        case .denied: "Denied in System Settings"
        case .authorized: "Allowed"
        case .provisional: "Provisional"
        }
    }

    public var isGranted: Bool {
        self == .authorized || self == .provisional
    }
}

/// `UNUserNotificationCenterDelegate` that displays local alerts while Drover is open in the foreground.
public final class ForegroundNotificationDelegate: NSObject, UNUserNotificationCenterDelegate, Sendable {
    public static let shared = ForegroundNotificationDelegate()
    public static let foregroundOptions: UNNotificationPresentationOptions = [.banner, .list, .sound]

    public override init() {
        super.init()
    }

    /// Registers `shared` as `UNUserNotificationCenter.current().delegate` when running in an app bundle.
    @MainActor
    public static func install() {
        guard Bundle.main.bundleURL.pathExtension == "app" else { return }
        let center = UNUserNotificationCenter.current()
        if center.delegate == nil {
            center.delegate = shared
        }
    }

    public func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        willPresent notification: UNNotification,
        withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        completionHandler(Self.foregroundOptions)
    }
}

/// Abstract notification dispatcher (UNUserNotificationCenter in app, recording fake in unit tests).
public protocol NotificationDispatcher: Sendable {
    func installForegroundDelegate() async
    func authorizationStatus() async -> NotificationPermission
    func requestAuthorization() async throws -> Bool
    func deliver(id: String, title: String, subtitle: String?, body: String) async
}

public extension NotificationDispatcher {
    func installForegroundDelegate() async {}
}

/// Live `UNUserNotificationCenter` implementation for iPhone, iPad, and macOS.
public struct SystemNotificationDispatcher: NotificationDispatcher, Sendable {
    public init() {}

    public func installForegroundDelegate() async {
        await MainActor.run {
            ForegroundNotificationDelegate.install()
        }
    }

    public func authorizationStatus() async -> NotificationPermission {
        guard Bundle.main.bundleURL.pathExtension == "app" else { return .unknown }
        await installForegroundDelegate()
        let settings = await UNUserNotificationCenter.current().notificationSettings()
        switch settings.authorizationStatus {
        case .notDetermined: return .notDetermined
        case .denied: return .denied
        case .authorized: return .authorized
        case .provisional: return .provisional
        case .ephemeral: return .authorized
        @unknown default: return .unknown
        }
    }

    public func requestAuthorization() async throws -> Bool {
        guard Bundle.main.bundleURL.pathExtension == "app" else { return false }
        await installForegroundDelegate()
        return try await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .badge, .sound])
    }

    public func deliver(id: String, title: String, subtitle: String?, body: String) async {
        guard Bundle.main.bundleURL.pathExtension == "app" else { return }
        await installForegroundDelegate()
        let content = UNMutableNotificationContent()
        content.title = title
        if let subtitle { content.subtitle = subtitle }
        content.body = body
        content.sound = .default
        let request = UNNotificationRequest(identifier: id, content: content, trigger: nil)
        try? await UNUserNotificationCenter.current().add(request)
    }
}

/// Observable notification state and de-duplicated alert evaluator driven by Rust `FfiBoardState` updates.
@MainActor
@Observable
public final class NotificationCoordinator {
    public static let defaultMaxSeenEventSeqs: Int = 5_000

    public var permission: NotificationPermission = .unknown
    public var lastStatusNote: String?
    public private(set) var maxSeenEventSeqs: Int

    public var seenEventSeqCount: Int { seenEventSeqs.count }

    private let dispatcher: any NotificationDispatcher
    private var epoch: UInt64 = 0
    private var primed = false
    private var primedLimits = false
    private var seenAskIDs: Set<String> = []
    private var seenEventSeqs: Set<Int64> = []
    private var evictedEventSeqFloor: Int64?
    private var lastEventWindowNewestSeq: Int64?
    private var seenLimitedAccounts: Set<String> = []

    public init(
        dispatcher: any NotificationDispatcher = SystemNotificationDispatcher(),
        maxSeenEventSeqs: Int = NotificationCoordinator.defaultMaxSeenEventSeqs
    ) {
        self.dispatcher = dispatcher
        self.maxSeenEventSeqs = max(1, maxSeenEventSeqs)
    }

    /// Updates the maximum number of seen event sequences retained for deduplication (clamped to `>= 1`),
    /// immediately trimming older retained entries above the cap.
    public func setMaxSeenEventSeqs(_ limit: Int) {
        maxSeenEventSeqs = max(1, limit)
        trimSeenEventSeqsIfNeeded()
    }

    /// Resets per-server de-duplication state so the next snapshot primes silently.
    public func reset() {
        epoch &+= 1
        primed = false
        primedLimits = false
        seenAskIDs.removeAll()
        resetEventDeduplication()
        seenLimitedAccounts.removeAll()
    }

    /// Resets only event-sequence deduplication state (e.g. when the daemon rewinds or clears event history)
    /// without disturbing ask/rate-limit priming on the same server.
    public func resetEventDeduplication() {
        seenEventSeqs.removeAll()
        evictedEventSeqFloor = nil
        lastEventWindowNewestSeq = nil
    }

    public func refreshPermission() async {
        await dispatcher.installForegroundDelegate()
        permission = await dispatcher.authorizationStatus()
    }

    public func enableAlerts() async -> Bool {
        do {
            await dispatcher.installForegroundDelegate()
            let granted = try await dispatcher.requestAuthorization()
            permission = await dispatcher.authorizationStatus()
            lastStatusNote = granted ? "Alerts enabled while Drover is open" : "Notifications denied in Settings"
            return granted
        } catch {
            lastStatusNote = error.localizedDescription
            return false
        }
    }

    public func sendTestNotification() async {
        await dispatcher.installForegroundDelegate()
        await dispatcher.deliver(
            id: "drover-test-\(UUID().uuidString)",
            title: "Drover Alerts Ready",
            subtitle: "Test Notification",
            body: "Owner asks and rate-limit escalations will alert while Drover is open."
        )
        lastStatusNote = "Test notification delivered"
    }

    /// Evaluates a freshly reduced `FfiBoardState` and posts native notifications for newly arrived alerts.
    public func process(state: FfiBoardState, settings: AlertSettings) async {
        let currentEpoch = epoch
        let snap = state.snapshot
        let hasStatus = snap.status != nil
        let openAsks = snap.asks.filter { $0.status == "open" }
        let limitedAccounts = collectLimitedAccounts(snap.status)
        let recentEvents = snap.events

        // Ignore unfetched placeholder snapshots so the first real board state primes silently.
        if !primed, snap.fetchedAt == 0, !hasStatus, openAsks.isEmpty, recentEvents.isEmpty {
            return
        }

        if !primed {
            primed = true
            seenAskIDs = Set(openAsks.map(\.id))
            seenEventSeqs = Set(recentEvents.map(\.seq))
            evictedEventSeqFloor = nil
            lastEventWindowNewestSeq = recentEvents.map(\.seq).max()
            trimSeenEventSeqsIfNeeded()
            if hasStatus {
                primedLimits = true
                seenLimitedAccounts = limitedAccounts
            }
            return
        }

        syncEventWindow(for: recentEvents)

        guard settings.enabled else {
            seenAskIDs.formUnion(openAsks.map(\.id))
            for ev in recentEvents {
                _ = recordSeenEventSeq(ev.seq)
            }
            trimSeenEventSeqsIfNeeded()
            if hasStatus {
                primedLimits = true
                seenLimitedAccounts = limitedAccounts
            }
            return
        }

        var deliveries: [(id: String, title: String, subtitle: String?, body: String)] = []

        if settings.ownerAsks {
            for ask in openAsks where seenAskIDs.insert(ask.id).inserted {
                let target = ask.issue.map { "\(ask.repo)#\($0)" } ?? ask.repo
                deliveries.append((
                    id: "drover-ask-\(ask.id)",
                    title: "Needs You · \(target)",
                    subtitle: ask.kind.isEmpty ? nil : ask.kind.uppercased(),
                    body: ask.question
                ))
            }
        } else {
            seenAskIDs.formUnion(openAsks.map(\.id))
        }

        if hasStatus {
            if !primedLimits {
                primedLimits = true
                seenLimitedAccounts = limitedAccounts
            } else {
                if settings.rateLimits {
                    for acctKey in limitedAccounts.sorted() where !seenLimitedAccounts.contains(acctKey) {
                        deliveries.append((
                            id: "drover-limit-\(acctKey)",
                            title: "Quota Rate-Limited",
                            subtitle: acctKey,
                            body: "Shed account \(acctKey) hit a rate limit; open Limits to inspect rotation."
                        ))
                    }
                }
                seenLimitedAccounts = limitedAccounts
            }
        }

        for ev in recentEvents where recordSeenEventSeq(ev.seq) {
            let kind = ev.kind.lowercased()
            let target = ev.issue.map { "\(ev.repo)#\($0)" } ?? ev.repo
            if settings.merges && kind == "merged" {
                deliveries.append((
                    id: "drover-ev-\(ev.seq)",
                    title: "Merged · \(target)",
                    subtitle: ev.actor,
                    body: ParsedEventData.parse(ev.dataJson).summary ?? "Issue merged to integration branch."
                ))
            } else if settings.checkFailures && (kind.contains("fail") || kind == "checks-failed" || kind == "error") {
                let parsed = ParsedEventData.parse(ev.dataJson)
                deliveries.append((
                    id: "drover-ev-\(ev.seq)",
                    title: "Check Alert · \(target)",
                    subtitle: ev.kind,
                    body: parsed.error
                        ?? parsed.summary
                        ?? "Lane reported a failure."
                ))
            }
        }
        trimSeenEventSeqsIfNeeded()

        for item in deliveries {
            guard epoch == currentEpoch else { return }
            await dispatcher.deliver(
                id: item.id,
                title: item.title,
                subtitle: item.subtitle,
                body: item.body
            )
        }
    }

    private func syncEventWindow(for recentEvents: [FfiEventRecord]) {
        guard !recentEvents.isEmpty else {
            if !seenEventSeqs.isEmpty || evictedEventSeqFloor != nil || lastEventWindowNewestSeq != nil {
                resetEventDeduplication()
            }
            return
        }
        let seqs = recentEvents.map(\.seq)
        guard let nextMin = seqs.min(), let nextMax = seqs.max() else { return }
        if let previousNewest = lastEventWindowNewestSeq {
            let jumpedForward = previousNewest < Int64.max && nextMin > previousNewest + 1
            let rewound = nextMax < previousNewest
            if jumpedForward || rewound {
                resetEventDeduplication()
                lastEventWindowNewestSeq = nextMax
            } else {
                lastEventWindowNewestSeq = max(previousNewest, nextMax)
            }
        } else {
            lastEventWindowNewestSeq = nextMax
        }
    }

    private func recordSeenEventSeq(_ seq: Int64) -> Bool {
        if let floor = evictedEventSeqFloor, seq <= floor {
            return false
        }
        return seenEventSeqs.insert(seq).inserted
    }

    private func trimSeenEventSeqsIfNeeded() {
        guard seenEventSeqs.count > maxSeenEventSeqs else { return }
        let sorted = seenEventSeqs.sorted(by: >)
        let kept = sorted.prefix(maxSeenEventSeqs)
        if let highestEvicted = sorted.dropFirst(maxSeenEventSeqs).first {
            evictedEventSeqFloor = max(evictedEventSeqFloor ?? highestEvicted, highestEvicted)
        }
        seenEventSeqs = Set(kept)
    }

    private func collectLimitedAccounts(_ status: FfiStatusSnapshot?) -> Set<String> {
        guard let status else { return [] }
        var limited: Set<String> = []
        for group in status.accounts {
            for acct in group.accounts {
                let isLimited = acct.limitedUntil != nil || acct.state.lowercased().contains("limit")
                if isLimited {
                    limited.insert("\(group.provider)/\(acct.name)")
                }
            }
        }
        return limited
    }
}
