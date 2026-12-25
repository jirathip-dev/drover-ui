// The Home Screen icon choice. iOS keeps the chosen icon itself, so nothing is stored here.
import Observation

/// An app icon setting: follow the device, or stay light or dark.
public enum AppIconChoice: CaseIterable, Sendable {
    case matchDevice, light, dark

    /// The alternate icon in the asset catalog, or `nil` for the primary icon that follows the device.
    public var alternateName: String? {
        switch self {
        case .matchDevice: nil
        case .light: "AppIconLight"
        case .dark: "AppIconDark"
        }
    }

    public init(alternateName: String?) {
        self = Self.allCases.first { $0.alternateName == alternateName } ?? .matchDevice
    }

    internal func label(device: String) -> String {
        switch self {
        case .matchDevice: "Match \(device)"
        case .light: "Light"
        case .dark: "Dark"
        }
    }
}

/// Reads and changes the app icon through the host app. It stays unavailable where the system has no such setting.
@MainActor @Observable
public final class AppIconSetting {
    public private(set) var choice = AppIconChoice.matchDevice
    public private(set) var device = "iPhone"
    public private(set) var isChanging = false
    private var change: (@MainActor (String?) async throws -> Void)?

    public var isAvailable: Bool { change != nil }

    public init() {}

    /// Starts from the icon the system shows now and keeps `change` for later choices.
    public func connect(
        device: String, current: String?, change: @escaping @MainActor (String?) async throws -> Void
    ) {
        self.device = device
        choice = AppIconChoice(alternateName: current)
        self.change = change
    }

    /// Changes the icon, and returns to the previous choice when the system refuses.
    public func choose(_ next: AppIconChoice) async throws {
        guard let change, next != choice, !isChanging else { return }
        let previous = choice
        choice = next
        isChanging = true
        defer { isChanging = false }
        do {
            try await change(next.alternateName)
        } catch {
            choice = previous
            throw error
        }
    }
}
