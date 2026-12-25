import Observation
import SwiftUI

/// Something a person can feel. Callers name the event; `feedback` alone decides how it feels.
/// Pull to refresh has no event: the system refresh control plays its own light tick, and ours would double it.
public enum HapticEvent: Equatable, Sendable {
    case tabChanged
    case optionChosen
    case answered
    case needsYou
    /// A failed answer. The text tells one error from another.
    case failed(String)

    public var feedback: SensoryFeedback {
        switch self {
        case .tabChanged, .optionChosen: .selection
        case .answered: .success
        case .needsYou: .warning
        case .failed: .error
        }
    }

    /// A light tick only makes sense at the touch. An outcome that comes too soon waits for its turn instead.
    var waits: Bool { self != .tabChanged && self != .optionChosen }

    var isFailure: Bool {
        if case .failed = self { true } else { false }
    }
}

/// Carries events from any screen or sheet to the one `sensoryFeedback` on the root view, within two time limits.
@MainActor
@Observable
public final class Haptics {
    public struct Pulse: Equatable, Sendable {
        public let count: Int
        public let event: HapticEvent
    }

    /// Shortest time between two vibrations.
    static let gap = Duration.milliseconds(600)
    /// How long the same error stays silent after it was felt.
    static let errorRepeat = Duration.seconds(10)

    public private(set) var pulse: Pulse?
    @ObservationIgnored private var lastPlayed: Duration?
    @ObservationIgnored private var errors: [String: Duration] = [:]
    @ObservationIgnored private var waiting: HapticEvent?
    private let now: @Sendable () -> Duration
    private let sleep: @Sendable (Duration) async throws -> Void

    public init(
        now: @escaping @Sendable () -> Duration = Haptics.uptime(),
        sleep: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) }
    ) {
        self.now = now
        self.sleep = sleep
    }

    /// A clock that only moves forward and starts at zero.
    public nonisolated static func uptime() -> @Sendable () -> Duration {
        let start = ContinuousClock.now
        return { ContinuousClock.now - start }
    }

    public func play(_ event: HapticEvent) {
        let time = now()
        if case .failed(let text) = event, let felt = errors[text], time - felt < Self.errorRepeat { return }
        if waiting != nil {
            if event.isFailure { waiting = event }
            return
        }
        guard let lastPlayed, time - lastPlayed < Self.gap else { return emit(event) }
        guard event.waits else { return }
        waiting = event
        let rest = Self.gap - (time - lastPlayed)
        Task { [weak self, sleep] in
            try? await sleep(rest)
            self?.emitWaiting()
        }
    }

    private func emitWaiting() {
        guard let event = waiting else { return }
        waiting = nil
        emit(event)
    }

    private func emit(_ event: HapticEvent) {
        let time = now()
        lastPlayed = time
        if case .failed(let text) = event {
            errors = errors.filter { time - $0.value < Self.errorRepeat }
            errors[text] = time
        }
        pulse = Pulse(count: (pulse?.count ?? 0) + 1, event: event)
    }

    /// The binding a control writes to, so only a person changing the value is felt.
    public func binding<Value: Equatable & Sendable>(
        _ selection: Binding<Value>, plays event: HapticEvent
    ) -> Binding<Value> {
        Binding {
            selection.wrappedValue
        } set: { next in
            guard next != selection.wrappedValue else { return }
            selection.wrappedValue = next
            self.play(event)
        }
    }
}

/// Plays haptics on iPhone and iPad only; the system decides whether they are felt.
struct HapticFeedback: ViewModifier {
    let haptics: Haptics

    func body(content: Content) -> some View {
        #if os(iOS)
            content.sensoryFeedback(trigger: haptics.pulse) { _, pulse in pulse?.event.feedback }
        #else
            content
        #endif
    }
}
