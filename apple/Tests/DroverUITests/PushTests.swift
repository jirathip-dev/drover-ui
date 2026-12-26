// APNs registration, Pin Watch, the widget snapshot and alert deep links, against an in-memory server and host.
import DroverFFI
@testable import DroverUI
import Foundation
import Testing

@MainActor
private final class FakeHost: WatchHost {
    var allowed = true
    var running: [String] = []
    var shown: [String: FfiFleetCounters] = [:]

    func start(_ counters: FfiFleetCounters) throws -> String {
        running = ["W1"]
        shown["W1"] = counters
        return "W1"
    }
    func update(_ id: String, _ counters: FfiFleetCounters) async { shown[id] = counters }
    func end(_ id: String) async { running.removeAll { $0 == id } }
}

private func counters(asks: UInt64 = 0) -> FfiFleetCounters {
    FfiFleetCounters(openAsks: asks, activeLanes: 2, checking: 1, alerts: 0)
}

private func scratchDefaults() throws -> UserDefaults {
    try #require(UserDefaults(suiteName: "drover-push-\(UUID().uuidString)"))
}

@MainActor
private func settle(_ until: () -> Bool) async {
    for _ in 0..<2_000 where !until() { await Task.yield() }
}

@MainActor
private struct Device {
    let service = ControlledBoardService()
    let host = FakeHost()
    let defaults: UserDefaults
    let push: PushCoordinator

    init() throws {
        defaults = try scratchDefaults()
        push = PushCoordinator(env: .sandbox, defaults: defaults)
        push.host = host
        push.requestDeviceToken = { [push] in push.received(deviceToken: Data("D1".utf8)) }
        push.attach(service)
    }

    /// Turns alerts on and returns while their registration hangs; the result lets it finish.
    func hangRegistration() async -> () -> Void {
        let (entered, enter) = AsyncStream.makeStream(of: Void.self)
        let (released, release) = AsyncStream.makeStream(of: Void.self)
        service.setPushGate {
            enter.yield()
            for await _ in released { return }
        }
        push.setAlerts(wanted: true, permitted: true)
        for await _ in entered { break }
        service.setPushGate(nil)
        return { release.yield() }
    }
}

@MainActor
private func board(
    _ service: any BoardService, demo: Bool = false, permission: NotificationPermission = .authorized,
    dispatcher: RecordingNotificationDispatcher? = nil, push: PushCoordinator? = nil
) throws -> BoardModel {
    let notifications = NotificationCoordinator(
        dispatcher: dispatcher ?? RecordingNotificationDispatcher(status: permission)
    )
    return BoardModel(
        service: service, isDemoMode: demo, credentials: MemoryCredentials(),
        preferencesStore: MemoryPreferences(initial: UserPreferences(alerts: AlertSettings(enabled: true))),
        notifications: notifications,
        push: try push ?? PushCoordinator(env: .production, defaults: scratchDefaults()),
        share: FleetShare(path: nil) {}
    )
}

@MainActor
struct PushTests {
    @Test func alertsAreOnOnlyAfterPermissionAppleAndTheServerAgree() async throws {
        let device = try Device()
        device.push.setAlerts(wanted: true, permitted: false)
        await device.push.idle()
        #expect(!device.push.status.on)
        #expect(device.service.pushCalls.isEmpty)

        device.push.setAlerts(wanted: true, permitted: true)
        #expect(!device.push.status.on)
        device.push.received(startToken: Data("S1".utf8))
        await device.push.idle()
        #expect(device.push.status == FfiPushStatus(on: true, note: "On"))
        #expect(device.service.pushCalls == ["+alert D1 sandbox", "+start S1"])

        device.push.deviceTokenFailed("no entitlement")
        #expect(device.push.status == FfiPushStatus(on: false, note: "Apple refused this device: no entitlement"))
    }

    @Test func anUnconfiguredOrFailingServerNeverReadsAsOnAndIsRetried() async throws {
        let device = try Device()
        device.service.setPushReply(.success(FfiApnsRegistration(registered: true, enabled: false)))
        device.push.setAlerts(wanted: true, permitted: true)
        await device.push.idle()
        #expect(device.push.status == FfiPushStatus(on: false, note: "iOS push is turned off on the server"))

        device.service.setPushReply(.failure(.Network(message: "refused", offline: false)))
        device.push.sync(again: true)
        await device.push.idle()
        #expect(device.push.status == FfiPushStatus(on: false, note: "Could not reach the server"))

        device.service.setPushReply(.success(FfiApnsRegistration(registered: true, enabled: true)))
        device.push.sync()
        await device.push.idle()
        #expect(device.push.status.on)
        let calls = device.service.pushCalls.count
        device.push.sync()
        await device.push.idle()
        #expect(device.service.pushCalls.count == calls)
    }

    @Test func turningAlertsOffWithdrawsUntilTheServerHearsIt() async throws {
        let device = try Device()
        device.push.setAlerts(wanted: true, permitted: true)
        await device.push.idle()
        device.service.setPushReply(.failure(.Network(message: "refused", offline: true)))
        device.push.setAlerts(wanted: false, permitted: true)
        await device.push.idle()
        #expect(device.push.status == FfiPushStatus(on: false, note: "Off"))

        let relaunched = PushCoordinator(env: .sandbox, defaults: device.defaults)
        let server = ControlledBoardService()
        relaunched.attach(server)
        await relaunched.idle()
        #expect(server.pushCalls.isEmpty)
        relaunched.setAlerts(wanted: true, permitted: false)
        await relaunched.idle()
        #expect(server.pushCalls == ["-alert", "-start"])
        #expect(relaunched.deviceID == device.push.deviceID)
        relaunched.sync()
        await relaunched.idle()
        #expect(server.pushCalls.count == 2)
    }

    @Test func switchingServersMovesTheDeviceAfterWorkInFlight() async throws {
        let device = try Device()
        let release = await device.hangRegistration()
        let next = ControlledBoardService(url: "https://server-b.example")
        device.push.attach(next)
        await device.push.idle()
        #expect(next.pushCalls == ["+alert D1 sandbox"])
        #expect(device.push.status.on)
        #expect(device.service.pushCalls == ["+alert D1 sandbox"])
        release()
        await settle { next.pushCalls.count == 2 }
        #expect(device.service.pushCalls == ["+alert D1 sandbox", "-alert", "-all"])
        #expect(next.pushCalls == ["+alert D1 sandbox", "+alert D1 sandbox"])
        await device.push.idle()
        #expect(device.push.status.on)
    }

    @Test func reconnectingToTheSameServerRegistersOnlyAfterItsRemoval() async throws {
        let device = try Device()
        let release = await device.hangRegistration()
        device.push.attach(nil)
        let again = ControlledBoardService(sharingPushLogOf: device.service)
        device.push.attach(again)
        await settle { again.pushCalls.count > 1 }
        #expect(again.pushCalls == ["+alert D1 sandbox"])
        #expect(!device.push.status.on)
        release()
        await device.push.idle()
        #expect(again.pushCalls == ["+alert D1 sandbox", "-alert", "-all", "+alert D1 sandbox"])
        #expect(device.push.status.on)
    }

    @Test func reconnectingToTheSameServerRegistersAgainWithoutRemoval() async throws {
        let device = try Device()
        device.push.setAlerts(wanted: true, permitted: true)
        await device.push.idle()
        let again = ControlledBoardService()
        device.push.attach(again)
        await device.push.idle()
        #expect(again.pushCalls == ["+alert D1 sandbox"])
        #expect(device.service.pushCalls == ["+alert D1 sandbox"])
    }

    @Test func pinningKeepsTheWatchAndUnpinningEndsItWhenClear() async throws {
        let device = try Device()
        device.push.setAlerts(wanted: true, permitted: false)
        device.push.fleetChanged(counters())
        device.push.pin(counters())
        device.push.received(updateToken: Data("U1".utf8), activity: "W1")
        await device.push.idle()
        #expect(device.service.pushCalls == ["+W1 pinned U1"])
        device.push.sync()
        await device.push.idle()
        #expect(device.service.pushCalls == ["+W1 pinned U1"])
        #expect(device.push.isPinned && device.push.watchNote == nil)

        device.push.unpin()
        await device.push.idle()
        await settle { device.host.running.isEmpty }
        #expect(device.host.running.isEmpty && !device.push.isPinned)
        #expect(device.service.pushCalls == ["+W1 pinned U1", "-W1"])
    }

    @Test func aRelaunchKeepsOnlyThePinsStillOnScreen() async throws {
        let device = try Device()
        device.push.pin(counters())
        let relaunched = PushCoordinator(env: .sandbox, defaults: device.defaults)
        relaunched.host = device.host
        relaunched.sync(again: true)
        #expect(relaunched.pinned == ["W1"])

        let later = PushCoordinator(env: .sandbox, defaults: device.defaults)
        let host = FakeHost()
        let server = ControlledBoardService()
        later.attach(server)
        later.host = host
        await later.idle()
        #expect(!later.isPinned)
        #expect(server.pushCalls == ["-W1"])
        #expect(!PushCoordinator(env: .sandbox, defaults: device.defaults).isPinned)
        later.pin(counters(asks: 1))
        #expect(later.isPinned && host.shown["W1"]?.openAsks == 1)
    }

    @Test func aRelaunchRemovesEndedWatchesUntilTheServerHearsIt() async throws {
        let device = try Device()
        device.host.running = ["A1", "A2"]
        device.push.received(updateToken: Data("U1".utf8), activity: "A1")
        device.push.received(updateToken: Data("U2".utf8), activity: "A2")
        await device.push.idle()

        let server = ControlledBoardService()
        server.setPushReply(.failure(.Network(message: "refused", offline: true)))
        let host = FakeHost()
        host.running = ["A2"]
        for launch in 1...2 {
            let relaunched = PushCoordinator(env: .sandbox, defaults: device.defaults)
            relaunched.host = host
            relaunched.attach(server)
            await relaunched.idle()
            #expect(server.pushCalls == Array(repeating: "-A1", count: launch))
            guard launch == 2 else { continue }
            server.setPushReply(.success(FfiApnsRegistration(registered: true, enabled: true)))
            relaunched.sync()
            relaunched.sync()
            await relaunched.idle()
            #expect(server.pushCalls == ["-A1", "-A1", "-A1"])
        }

        let next = PushCoordinator(env: .sandbox, defaults: device.defaults)
        let other = ControlledBoardService(url: "https://server-b.example")
        next.attach(server)
        next.attach(other)
        await settle { server.pushCalls.count == 5 }
        #expect(server.pushCalls.suffix(2) == ["-alert", "-all"])
        next.host = FakeHost()
        await next.idle()
        #expect(other.pushCalls.isEmpty)
    }

    @Test func comingForwardDropsAPinThatEndedInTheBackground() async throws {
        let device = try Device()
        device.push.pin(counters())
        device.push.received(updateToken: Data("U1".utf8), activity: "W1")
        await device.push.idle()
        device.host.running = []
        device.push.sync()
        #expect(device.push.isPinned)
        device.push.sync(again: true)
        await device.push.idle()
        #expect(!device.push.isPinned)
        #expect(device.service.pushCalls == ["+W1 pinned U1", "-W1"])
    }

    @Test func comingForwardAsksAppleAgainOnlyWithoutAToken() async throws {
        let device = try Device()
        var asked = 0
        device.push.requestDeviceToken = { [push = device.push] in
            asked += 1
            if asked == 1 {
                push.deviceTokenFailed("try later")
            } else {
                push.received(deviceToken: Data("D1".utf8))
            }
        }
        device.push.sync(again: true)
        #expect(asked == 0)
        device.push.setAlerts(wanted: true, permitted: true)
        #expect(device.push.status.note == "Apple refused this device: try later")
        device.push.setAlerts(wanted: true, permitted: true)
        #expect(asked == 1)
        device.push.sync(again: true)
        await device.push.idle()
        #expect(asked == 2 && device.push.status.on)
        device.push.sync(again: true)
        await device.push.idle()
        #expect(asked == 2)
    }

    @Test func unpinningHandsAWatchBackWhileSomethingNeedsTheOwner() async throws {
        let device = try Device()
        device.host.running = ["A1"]
        device.push.received(updateToken: Data("U1".utf8), activity: "A1")
        device.push.fleetChanged(counters(asks: 1))
        await device.push.idle()
        device.push.pin(counters(asks: 1))
        await device.push.idle()
        device.push.unpin()
        await device.push.idle()
        #expect(device.service.pushCalls == ["+A1 U1", "+A1 pinned U1", "+A1 U1"])
        #expect(device.host.running == ["A1"])
        #expect(device.push.watchNote == "Stays until nothing needs you")
    }

    @Test func theAppDrawsAndEndsOnlyWatchesTheServerCannot() async throws {
        let device = try Device()
        device.host.running = ["A1"]
        device.push.fleetChanged(counters(asks: 1))
        #expect(device.host.shown.isEmpty)
        device.service.setPushReply(.success(FfiApnsRegistration(registered: true, enabled: false)))
        device.push.received(updateToken: Data("U1".utf8), activity: "A1")
        await device.push.idle()
        device.push.fleetChanged(counters(asks: 2))
        await settle { device.host.shown["A1"]?.openAsks == 2 }
        #expect(device.host.shown["A1"]?.openAsks == 2)
        device.push.fleetChanged(counters())
        await settle { device.host.running.isEmpty }
        #expect(device.host.running.isEmpty)
    }

    @Test(arguments: [
        .success(FfiApnsRegistration(registered: true, enabled: false)),
        .failure(.Network(message: "refused", offline: false)),
    ] as [Result<FfiApnsRegistration, FfiError>])
    func aBoardThatLoadedBeforeTheReplyIsDrawnOnceTheServerCannot(
        reply: Result<FfiApnsRegistration, FfiError>
    ) async throws {
        for (asks, pinned) in [(UInt64(1), false), (0, true), (0, false)] {
            let device = try Device()
            device.service.setPushReply(reply)
            device.host.running = ["A1"]
            device.host.shown["A1"] = counters(asks: 5)
            if pinned { device.push.pin(counters(asks: 5)) }
            device.push.fleetChanged(counters(asks: asks))
            #expect(device.host.shown["A1"]?.openAsks == 5)
            device.push.received(updateToken: Data("U1".utf8), activity: "A1")
            await device.push.idle()
            let ends = asks == 0 && !pinned
            await settle { ends ? device.host.running.isEmpty : device.host.shown["A1"]?.openAsks == asks }
            #expect(device.host.running == (ends ? [] : ["A1"]))
            #expect(device.host.shown["A1"]?.openAsks == (ends ? 5 : asks))
        }
    }

    @Test func numbersFromBeforeTheBackgroundNeverReplaceAPushedCard() async throws {
        let device = try Device()
        device.host.running = ["A1"]
        device.push.received(updateToken: Data("U1".utf8), activity: "A1")
        await device.push.idle()
        device.push.fleetChanged(counters())
        device.host.shown["A1"] = counters(asks: 4)
        device.service.setPushReply(.failure(.Network(message: "refused", offline: true)))
        device.push.sync(again: true)
        await device.push.idle()
        await settle { device.host.running.isEmpty }
        #expect(device.host.running == ["A1"] && device.host.shown["A1"]?.openAsks == 4)
        device.push.fleetChanged(counters())
        await settle { device.host.running.isEmpty }
        #expect(device.host.running.isEmpty)
    }

    @Test func aBlockedWatchSaysWhy() throws {
        let device = try Device()
        device.host.allowed = false
        device.push.pin(counters())
        #expect(!device.push.isPinned)
        #expect(device.push.watchNote == "Turn on Live Activities for Drover in iOS Settings")
    }

    @Test func theReasonGoesWhenLiveActivitiesAreAllowedAgainOrTheWatchEnds() async throws {
        let device = try Device()
        device.host.allowed = false
        device.push.sync(again: true)
        #expect(device.push.watchNote == "Turn on Live Activities for Drover in iOS Settings")
        device.host.allowed = true
        device.push.sync(again: true)
        #expect(device.push.watchNote == nil)

        device.service.setPushReply(.success(FfiApnsRegistration(registered: true, enabled: false)))
        device.push.pin(counters())
        device.push.received(updateToken: Data("U1".utf8), activity: "W1")
        await device.push.idle()
        #expect(device.push.watchNote == "Updates only while Drover is open")
        device.host.running = []
        device.push.activityEnded("W1")
        #expect(!device.push.isPinned && device.push.watchNote == nil)
    }

    @Test func theSettingsSwitchTurnsTheWatchOnAndOffAndFollowsIt() async throws {
        let defaults = try scratchDefaults()
        let host = FakeHost()
        func launch() throws -> BoardModel {
            let push = PushCoordinator(env: .sandbox, defaults: defaults)
            push.host = host
            let service = ControlledBoardService()
            service.setFleet(fleetWatchGlance(path: nil, counters: counters(asks: 1), now: 5))
            return try board(service, push: push)
        }
        let model = try launch()
        #expect(!model.push.isPinned && !model.canSwitchWatch)
        #expect(model.watchNote == "Waiting for the board to load")
        model.showFleetOnLockScreen(true)
        #expect(host.running.isEmpty)
        await model.share.idle()
        #expect(model.canSwitchWatch && model.watchNote == nil)
        model.showFleetOnLockScreen(true)
        #expect(model.push.isPinned && host.running == ["W1"] && host.shown["W1"]?.openAsks == 1)

        let relaunched = try launch()
        #expect(relaunched.push.isPinned && relaunched.canSwitchWatch)
        relaunched.showFleetOnLockScreen(false)
        await settle { host.running.isEmpty }
        #expect(!relaunched.push.isPinned && host.running.isEmpty)

        await relaunched.share.idle()
        relaunched.showFleetOnLockScreen(true)
        host.running = []
        #expect(try !launch().push.isPinned)
        host.allowed = false
        let blocked = try launch()
        await blocked.share.idle()
        #expect(!blocked.canSwitchWatch)
        #expect(blocked.watchNote == "Turn on Live Activities for Drover in iOS Settings")
    }

    @Test func theSettingsSwitchStaysOffForAnActivityAnAlertStarted() async throws {
        let push = PushCoordinator(env: .sandbox, defaults: try scratchDefaults())
        let host = FakeHost()
        host.running = ["A1"]
        push.host = host
        let service = ControlledBoardService()
        service.setFleet(fleetWatchGlance(path: nil, counters: counters(asks: 1), now: 5))
        let model = try board(service, push: push)
        await model.share.idle()
        #expect(!model.push.isPinned && host.running == ["A1"])
        model.showFleetOnLockScreen(true)
        #expect(model.push.pinned == ["A1"] && host.running == ["A1"])
    }

    @Test func theSettingsSwitchNeedsAServer() async throws {
        let demo = try board(ControlledBoardService(), demo: true)
        demo.push.host = FakeHost()
        demo.showFleetOnLockScreen(true)
        #expect(!demo.push.isPinned && !demo.canSwitchWatch)
        #expect(demo.watchNote == "Connect to a server first")
    }

    @Test func widgetsFollowTheConnectedServerAndForgetTheLast() async throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("drover-share-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: folder) }
        let path = folder.appendingPathComponent("fleet.json").path
        var reloads = 0
        let share = FleetShare(path: path) { reloads += 1 }
        let service = ControlledBoardService()
        service.setFleet(fleetWatchGlance(path: nil, counters: counters(asks: 1), now: 5))
        var seen: [FfiFleetCounters] = []
        share.publish(from: service) { counters, _ in seen.append(counters) }
        share.publish(from: service) { counters, _ in seen.append(counters) }
        await share.idle()
        #expect(seen == [counters(asks: 1)] && reloads == 1)
        #expect(share.latest?.headline == "1 needs you")

        share.record(counters(asks: 3))
        await share.idle()
        #expect(fleetGlance(path: path, now: 0)?.counters.openAsks == 3)

        share.publish(from: service) { _, _ in }
        share.leave()
        let next = ControlledBoardService(url: "https://server-b.example")
        next.setFleet(fleetWatchGlance(path: nil, counters: counters(), now: 6))
        share.publish(from: next) { counters, _ in seen.append(counters) }
        await share.idle()
        #expect(seen.last == counters())
        #expect(fleetGlance(path: path, now: 0) == nil)
        #expect(share.latest?.updatedAt == 6)
        share.leave()
        share.record(counters(asks: 9))
        await share.idle()
        #expect(share.latest == nil && fleetGlance(path: path, now: 0) == nil)
    }

    @Test func linksOpenTheirPlaceAndCloseWhatCoversIt() async throws {
        let model = try board(ControlledBoardService())
        let ask = try #require(model.openAsks.first)
        model.showSettings = true
        model.open(url: try #require(URL(string: "drover://asks/\(ask.id)")))
        #expect(model.showRequests && !model.showSettings && model.focusedAskID == ask.id)
        model.open(url: try #require(URL(string: "drover://status")))
        #expect(model.showLimits && !model.showRequests && model.focusedAskID == nil)
        model.open(url: try #require(URL(string: "drover://lanes")))
        #expect(model.selectedTab == .lanes && !model.showLimits)
        model.showLimits = true
        model.open(url: try #require(URL(string: "drover://fleet")))
        #expect(model.selectedTab == .fleet && !model.showLimits)
        model.showJobs = true
        model.open(url: try #require(URL(string: "https://example.com")))
        #expect(model.showJobs)
    }

    @Test func anAnsweredAskSaysSoInsteadOfOpeningAnEmptyPlace() async throws {
        let model = try board(ControlledBoardService())
        model.open(.ask(id: "gone"))
        await settle { model.toast?.text == "That question is no longer open" }
        #expect(model.toast?.text == "That question is no longer open")
    }

    @Test func aTappedAlertWaitsForUnsavedEdits() async throws {
        let model = try board(ControlledBoardService())
        model.showNewIssue = true
        model.hasUnsavedEdits = true
        model.open(.status)
        #expect(model.showNewIssue && !model.showLimits)
        model.hasUnsavedEdits = false
        #expect(model.showLimits && !model.showNewIssue)
        model.hasUnsavedEdits = true
        model.open(.lanes)
        model.disconnect()
        #expect(model.selectedTab == .fleet)
    }

    @Test func startingRegistersTheDeviceExceptInDemoMode() async throws {
        for demo in [false, true] {
            let service = ControlledBoardService()
            let model = try board(service, demo: demo)
            model.push.requestDeviceToken = { [push = model.push] in push.received(deviceToken: Data("D1".utf8)) }
            await model.start()
            await model.push.idle()
            #expect(service.pushCalls == (demo ? [] : ["+alert D1 production"]))
            #expect(model.push.status.on == !demo)
            model.stop()
        }
    }

    @Test func grantingPermissionInSettingsRegistersAtOnceAndTurningOffWithdraws() async throws {
        let service = ControlledBoardService()
        let model = try board(service, permission: .notDetermined)
        model.push.requestDeviceToken = { [push = model.push] in push.received(deviceToken: Data("D1".utf8)) }
        #expect(model.preferences.alerts.enabled && !model.push.status.on)
        await model.setAlerts(true)
        await model.push.idle()
        #expect(model.push.status.on)
        await model.setAlerts(false)
        await model.push.idle()
        #expect(!model.push.status.on && !model.preferences.alerts.enabled)
        #expect(service.pushCalls == ["+alert D1 production", "-alert", "-start"])
    }

    @Test func liveBoardsHideOnlyTheAlertsTheyRaiseThemselves() async throws {
        let model = try board(ControlledBoardService())
        let ask = FfiPushAlert(link: .ask(id: "new"), shownInApp: true)
        #expect(model.boardState.connection == .live && !model.boardState.stale)
        #expect(!model.receive(ask))
        #expect(model.receive(FfiPushAlert(link: .status, shownInApp: true)))
        #expect(model.receive(FfiPushAlert(link: .status, shownInApp: false)))
        #expect(model.receive(nil))
        model.preferences.alerts.enabled = false
        #expect(model.receive(ask))
    }

    @Test func aRateLimitPushShowsWhenTheBoardAlreadyKnewTheLimit() async throws {
        let limited = makeBoardState(
            accounts: [makeAccountGroup(provider: "claude", name: "pro-1", limited: true)], asks: [], events: []
        )
        let service = ControlledBoardService(state: limited)
        service.setRefreshHandler { _, _ in limited }
        let dispatcher = RecordingNotificationDispatcher(status: .authorized)
        let model = try board(service, dispatcher: dispatcher)
        await model.start()
        #expect(model.boardState.connection == .live && !model.boardState.stale)
        let pushed = try #require(parsePushAlert(userInfo: #"{"kind":"rate-limit","url":"drover://status"}"#))
        #expect(model.receive(pushed))
        await model.refresh()
        #expect(dispatcher.delivered().isEmpty)
        model.stop()
    }

    @Test func asksPushedWhileAwayAreNotAnnouncedAgain() async throws {
        let fleet = try AlertBoard()
        await fleet.launch(push: true)
        fleet.model.stop()
        fleet.serve(["ask-98", "ask-99"])
        fleet.model.open(.ask(id: "ask-99"))
        await fleet.model.start()
        #expect(fleet.model.focusedAskID == "ask-99" && fleet.announced.isEmpty)

        fleet.serve(["ask-98", "ask-99", "ask-100"])
        await fleet.model.refresh()
        #expect(fleet.announced == ["drover-ask-ask-100"])
        fleet.model.stop()
    }

    @Test func aRefreshBeforeTheReturnOrAFailedOneKeepsWaitingForTheBoard() async throws {
        let fleet = try AlertBoard()
        await fleet.launch(push: true)
        fleet.model.leaveScreen()
        fleet.serve(["ask-1"])
        await fleet.model.refresh()
        fleet.service.setPushReply(.failure(.Network(message: "refused", offline: true)))
        fleet.model.push.sync(again: true)
        await fleet.model.push.idle()
        #expect(!fleet.model.push.status.on)
        fleet.model.leaveScreen()
        fleet.service.failNextRefreshes([.Network(message: "refused", offline: true)])
        await fleet.model.start()
        fleet.serve(["ask-1", "ask-2"])
        await fleet.model.refresh()
        #expect(fleet.announced.isEmpty)
        fleet.serve(["ask-1", "ask-2", "ask-3"])
        await fleet.model.refresh()
        #expect(fleet.announced == ["drover-ask-ask-3"])
        fleet.model.stop()
    }

    @Test func withoutServerPushTheReturnAnnouncesAllButTheTappedAsk() async throws {
        let fleet = try AlertBoard()
        await fleet.launch(push: false)
        fleet.model.stop()
        fleet.serve(["ask-98", "ask-99"])
        fleet.model.hasUnsavedEdits = true
        fleet.model.open(.ask(id: "ask-99"))
        await fleet.model.start()
        #expect(fleet.announced == ["drover-ask-ask-98"])
        fleet.model.stop()
    }

    @Test func everyPushedAskAlertsExactlyOnceAroundTheReturn() async throws {
        func ask(_ id: String) -> FfiPushAlert { FfiPushAlert(link: .ask(id: id), shownInApp: true) }
        let fleet = try AlertBoard()
        await fleet.launch(push: true)
        fleet.model.leaveScreen()
        #expect(fleet.model.receive(ask("early")))
        fleet.serve(["quiet"])
        await fleet.model.start()
        #expect(fleet.model.receive(ask("quiet")))
        fleet.serve(["quiet", "early"])
        await fleet.model.refresh()
        #expect(fleet.announced.isEmpty)

        #expect(!fleet.model.receive(ask("promised")))
        fleet.model.leaveScreen()
        fleet.serve(["quiet", "early", "promised"])
        await fleet.model.start()
        #expect(fleet.announced == ["drover-ask-promised"])
        fleet.model.stop()
    }
}

@MainActor
private struct AlertBoard {
    let service = ControlledBoardService(state: makeBoardState(asks: [], events: []))
    let dispatcher = RecordingNotificationDispatcher(status: .authorized)
    let model: BoardModel

    init() throws { model = try board(service, dispatcher: dispatcher) }

    var announced: [String] { dispatcher.delivered().map(\.id) }

    func launch(push: Bool) async {
        if push { model.push.requestDeviceToken = { [push = model.push] in push.received(deviceToken: Data("D1".utf8)) } }
        serve([])
        await model.start()
        await model.push.idle()
        #expect(model.push.status.on == push)
    }

    func serve(_ ids: [String]) {
        let asks = ids.map { id in
            FfiAskRecord(
                id: id, repo: "drover-ui", issue: nil, kind: "ask", question: "Ship it?", options: [],
                status: "open", answer: nil, answeredBy: nil, createdAt: 0, answeredAt: nil, images: []
            )
        }
        service.setRefreshHandler { _, _ in makeBoardState(asks: asks, events: []) }
    }
}
