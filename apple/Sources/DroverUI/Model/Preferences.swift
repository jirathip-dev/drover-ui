// Non-secret UI preferences (active tab, look, colour scheme, pack, done window, alert toggles).
import Foundation

/// Primary navigation sections mirroring the Web UI's 4-tab layout.
public enum BoardTab: String, Sendable, CaseIterable, Identifiable, Codable {
    case queue
    case events
    case lanes
    case ops

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .queue: "Queue"
        case .events: "Events"
        case .lanes: "Lanes"
        case .ops: "Ops"
        }
    }

    public var icon: String {
        switch self {
        case .queue: "checklist"
        case .events: "text.alignleft"
        case .lanes: "bolt.horizontal.circle"
        case .ops: "wrench.and.screwdriver"
        }
    }
}

/// Supported lookback windows for the Queue tab's `done 24h` section.
public enum DoneWindow: UInt64, Sendable, CaseIterable, Identifiable {
    case day = 24
    case twoDays = 48
    case week = 168

    public var id: UInt64 { rawValue }

    public var label: String {
        switch self {
        case .day: "24h"
        case .twoDays: "48h"
        case .week: "7d"
        }
    }
}

/// Notification alert categories toggled in Settings.
public struct AlertSettings: Codable, Equatable, Sendable {
    public var enabled: Bool
    public var ownerAsks: Bool
    public var rateLimits: Bool
    public var merges: Bool
    public var checkFailures: Bool

    public init(
        enabled: Bool = false,
        ownerAsks: Bool = true,
        rateLimits: Bool = true,
        merges: Bool = false,
        checkFailures: Bool = true
    ) {
        self.enabled = enabled
        self.ownerAsks = ownerAsks
        self.rateLimits = rateLimits
        self.merges = merges
        self.checkFailures = checkFailures
    }
}

/// Non-secret user preferences persisted in `UserDefaults`.
public struct UserPreferences: Equatable, Sendable {
    public var mode: LookMode
    public var scheme: SchemeID
    public var pack: PackID
    public var doneWindow: DoneWindow
    public var groupByRepo: Bool
    public var alerts: AlertSettings

    public init(
        mode: LookMode = .modern,
        scheme: SchemeID = .cleanDark,
        pack: PackID = .farm,
        doneWindow: DoneWindow = .day,
        groupByRepo: Bool = true,
        alerts: AlertSettings = AlertSettings()
    ) {
        self.mode = mode
        self.scheme = scheme
        self.pack = pack
        self.doneWindow = doneWindow
        self.groupByRepo = groupByRepo
        self.alerts = alerts
    }
}

/// Storage abstraction for UI preferences (UserDefaults in production, in-memory in tests).
public protocol PreferencesStore: Sendable {
    func load() -> UserPreferences
    func save(_ prefs: UserPreferences)
}

/// `UserDefaults`-backed preferences store (never stores tokens).
public final class DefaultsPreferencesStore: PreferencesStore, @unchecked Sendable {
    private let defaults: UserDefaults
    private let prefix: String

    public init(defaults: UserDefaults = .standard, prefix: String = "drover.ui.") {
        self.defaults = defaults
        self.prefix = prefix
    }

    public func load() -> UserPreferences {
        let mode = defaults.string(forKey: prefix + "mode").flatMap(LookMode.init(rawValue:)) ?? .modern
        let scheme = defaults.string(forKey: prefix + "scheme").flatMap(SchemeID.init(rawValue:)) ?? .cleanDark
        let pack = defaults.string(forKey: prefix + "pack").flatMap(PackID.init(rawValue:)) ?? .farm
        let rawHours = defaults.object(forKey: prefix + "doneHours") as? Int
        let doneWindow = rawHours.flatMap { DoneWindow(rawValue: UInt64($0)) } ?? .day
        let groupByRepo = defaults.object(forKey: prefix + "groupByRepo") as? Bool ?? true
        let alerts: AlertSettings =
            defaults.data(forKey: prefix + "alerts").flatMap { try? JSONDecoder().decode(AlertSettings.self, from: $0) }
            ?? AlertSettings()
        return UserPreferences(
            mode: mode, scheme: scheme, pack: pack, doneWindow: doneWindow, groupByRepo: groupByRepo, alerts: alerts
        )
    }

    public func save(_ prefs: UserPreferences) {
        defaults.set(prefs.mode.rawValue, forKey: prefix + "mode")
        defaults.set(prefs.scheme.rawValue, forKey: prefix + "scheme")
        defaults.set(prefs.pack.rawValue, forKey: prefix + "pack")
        defaults.set(Int(prefs.doneWindow.rawValue), forKey: prefix + "doneHours")
        defaults.set(prefs.groupByRepo, forKey: prefix + "groupByRepo")
        if let encoded = try? JSONEncoder().encode(prefs.alerts) {
            defaults.set(encoded, forKey: prefix + "alerts")
        }
    }
}
