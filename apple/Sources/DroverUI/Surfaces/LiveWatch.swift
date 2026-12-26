// ActivityKit side of the fleet watch: the attributes the server names, and the bridge to `PushCoordinator`.
#if os(iOS)
    import ActivityKit
    import DroverFFI
    import Foundation

    /// Live Activity the server starts by name; it carries counters only.
    public struct DroverActivityAttributes: ActivityAttributes, Sendable {
        public struct ContentState: Codable, Hashable, Sendable {
            public var openAsks: UInt64
            public var activeLanes: UInt64
            public var checking: UInt64
            public var alerts: UInt64

            enum CodingKeys: String, CodingKey {
                case openAsks = "open_asks"
                case activeLanes = "active_lanes"
                case checking
                case alerts
            }

            public init(_ counters: FfiFleetCounters) {
                openAsks = counters.openAsks
                activeLanes = counters.activeLanes
                checking = counters.checking
                alerts = counters.alerts
            }

            public var counters: FfiFleetCounters {
                FfiFleetCounters(
                    openAsks: openAsks, activeLanes: activeLanes, checking: checking, alerts: alerts
                )
            }
        }

        public init() {}
    }

    /// `ActivityKit` host that reports every token, state change and pushed counter to the board.
    @MainActor
    public final class LiveWatch: WatchHost {
        public typealias Watch = Activity<DroverActivityAttributes>

        private weak var model: BoardModel?
        private var tracked: [String: [Task<Void, Never>]] = [:]
        private var observers: [Task<Void, Never>] = []

        public init() {}

        public var allowed: Bool { ActivityAuthorizationInfo().areActivitiesEnabled }

        public var running: [String] { activities.map(\.id) }

        private var activities: [Watch] {
            Watch.activities.filter { $0.activityState == .active || $0.activityState == .stale }
        }

        /// Follows running and future activities, including those a push starts while the app is asleep.
        public func attach(_ model: BoardModel) {
            self.model = model
            model.push.host = self
            for activity in activities { track(activity) }
            observers = [
                Task { [weak self] in
                    for await token in Watch.pushToStartTokenUpdates {
                        self?.model?.push.received(startToken: token)
                    }
                },
                Task { [weak self] in
                    for await activity in Watch.activityUpdates { self?.track(activity) }
                },
                Task { [weak self] in
                    for await _ in ActivityAuthorizationInfo().activityEnablementUpdates {
                        self?.model?.push.checkWatchAllowed()
                    }
                },
            ]
        }

        public func start(_ counters: FfiFleetCounters) throws -> String {
            let activity = try Watch.request(
                attributes: DroverActivityAttributes(), content: Self.content(counters), pushType: .token
            )
            track(activity)
            return activity.id
        }

        public func update(_ id: String, _ counters: FfiFleetCounters) async {
            await Self.show(Self.content(counters), on: id)
        }

        public func end(_ id: String) async {
            await Self.show(nil, on: id)
        }

        private nonisolated static func show(_ content: ActivityContent<Watch.ContentState>?, on id: String) async {
            for activity in Watch.activities where activity.id == id {
                if let content {
                    await activity.update(content)
                } else {
                    await activity.end(nil, dismissalPolicy: .immediate)
                }
            }
        }

        private static func content(_ counters: FfiFleetCounters) -> ActivityContent<Watch.ContentState> {
            ActivityContent(state: Watch.ContentState(counters), staleDate: .now.addingTimeInterval(30 * 60))
        }

        private func track(_ activity: Watch) {
            let id = activity.id
            guard tracked[id] == nil else { return }
            tracked[id] = [
                Task { [weak self] in
                    for await token in activity.pushTokenUpdates {
                        self?.model?.push.received(updateToken: token, activity: id)
                    }
                },
                Task { [weak self] in
                    for await content in activity.contentUpdates {
                        guard let model = self?.model, model.push.isServed(id) == true else { continue }
                        model.share.record(content.state.counters)
                    }
                },
                Task { [weak self] in
                    for await state in activity.activityStateUpdates where state == .ended || state == .dismissed {
                        self?.ended(id)
                        return
                    }
                },
            ]
        }

        private func ended(_ id: String) {
            model?.push.activityEnded(id)
            for task in tracked.removeValue(forKey: id) ?? [] { task.cancel() }
        }
    }
#endif
