// Which rows swipe to what, and that VoiceOver lists the same actions.
import AppKit
import DroverFFI
@testable import DroverUI
import Foundation
import SwiftUI
import Testing

@MainActor
private func board() -> BoardModel {
    BoardModel(
        service: ControlledBoardService(), credentials: MemoryCredentials(), preferencesStore: MemoryPreferences()
    )
}

private func event(_ kind: String, _ json: String) -> FfiEventRecord {
    FfiEventRecord(seq: 7, ts: FixtureData.now, repo: "drover-ui", issue: 51, kind: kind, actor: "drover", dataJson: json)
}

/// The custom actions VoiceOver lists for the row in `view`.
@MainActor
private func voiceOver(_ view: some View, run name: String? = nil) async -> [String] {
    let flag = "AXEnhancedUserInterface"
    NSApplication.shared.perform(Selector(("accessibilitySetValue:forAttribute:")), with: true, with: flag)
    let host = NSHostingView(rootView: ScrollView { view }.modifier(RowSwipePage()).environment(\.rowsSwipe, true))
    let window = NSWindow(
        contentRect: CGRect(x: -20_000, y: -20_000, width: 390, height: 300), styleMask: .borderless,
        backing: .buffered, defer: false
    )
    window.isReleasedWhenClosed = false
    window.contentView = host
    window.orderBack(nil)
    defer { window.close() }
    func walk(_ node: Any, _ depth: Int) -> [NSAccessibilityCustomAction] {
        guard depth < 30, let node = node as? NSObject else { return [] }
        let key = "accessibilityCustomActions"
        let own = node.responds(to: Selector((key))) ? node.value(forKey: key) as? [NSAccessibilityCustomAction] : nil
        let children = node.value(forKey: "accessibilityChildren") as? [Any] ?? []
        return (own ?? []) + children.flatMap { walk($0, depth + 1) }
    }
    var found: [NSAccessibilityCustomAction] = []
    for _ in 0..<100 where found.isEmpty {
        host.layoutSubtreeIfNeeded()
        window.displayIfNeeded()
        found = walk(host, 0)
        await Task.yield()
    }
    if let name { #expect(found.first { $0.name == name }?.handler?() == true) }
    return found.map(\.name)
}

@Suite("Row actions", .serialized)
@MainActor
struct RowActionTests {
    private let answer = RowAction.answer(ask: "ask-51-design")
    private func pull(_ number: Int) throws -> RowAction {
        .pull(try #require(URL(string: "https://anvil.local/drover-ui/pulls/\(number)")))
    }

    @Test func queueRowsOfferTheirQuestionAndTheirPullRequest() throws {
        let model = board()
        let queue = model.snapshot.queue
        #expect(queue.map { model.actions(for: $0) } == [[answer, try pull(67)], [try pull(68)], [], []])
        let done = model.snapshot.recentDone
        #expect(done.first.map { model.actions(for: $0) } == [try pull(66)])
    }

    @Test func aFinishedLaneKeepsItsPullRequestButNoLongerNeedsYou() throws {
        let model = board()
        let lanes = model.snapshot.lanes
        #expect(lanes.map { model.actions(for: $0) } == [[answer, try pull(67)], [try pull(68)], [try pull(66)]])
        let lane = try #require(lanes.first)
        let ended = FfiLaneInfo(
            name: "old", repo: lane.repo, issue: lane.issue, role: "impl", state: "exited", cwd: "", exit: 0,
            acp: nil, account: nil, model: nil, effort: nil, since: nil, tokS: nil, rssBytes: nil, cpuPct: nil,
            branch: nil, prNumber: nil, isLive: false
        )
        #expect(model.actions(for: ended).isEmpty)
    }

    @Test func anEventOffersAnswerOnlyWhileItsOwnQuestionIsOpen() throws {
        let model = board()
        #expect(model.actions(for: event("ask-opened", #"{"id":"ask-51-design","question":"Ship?"}"#)) == [answer])
        #expect(model.actions(for: event("ask-opened", #"{"id":"ask-50","question":"Ship?"}"#)).isEmpty)
        #expect(model.actions(for: event("ask-answered", #"{"ask":"ask-51-design"}"#)).isEmpty)
        #expect(model.actions(for: event("merged", #"{"pr":67}"#)) == [try pull(67)])
        #expect(model.actions(for: event("lane-ended", "{}")).isEmpty)
    }

    private func need(_ id: String, pr: UInt64? = 67, opens: FfiOpens) -> FfiNeedRow {
        FfiNeedRow(
            id: id, reference: "drover-ui#51", title: "Ship?", state: "Needs you", pr: pr, since: FixtureData.now,
            picture: FfiPicture(id: "horse", sheet: nil), opens: opens
        )
    }

    @Test func aFleetRowOffersItsOwnQuestionAndItsPullRequest() throws {
        let model = board()
        let lane = try #require(model.snapshot.lanes.first)
        #expect(model.actions(for: need("ask:ask-51-design", opens: .requests)) == [answer, try pull(67)])
        #expect(model.actions(for: need("ask:ask-51-design", pr: nil, opens: .requests)) == [answer])
        #expect(model.actions(for: need("ask:gone", opens: .requests)).isEmpty)
        #expect(model.actions(for: need("stuck-lane:x", opens: .lane(name: lane.name))) == [try pull(67)])
        #expect(model.actions(for: need("other", opens: .issue(repo: "drover-ui", issue: 51))) == [try pull(67)])
        #expect(model.actions(for: need("mirror", pr: nil, opens: .nothing)).isEmpty)
    }

    @Test func voiceOverListsTheSwipesOnFleet() async {
        #expect(await voiceOver(FleetView(model: board()).frame(height: 600)) == ["Answer"])
    }

    @Test func voiceOverListsTheSwipesOfEachRow() async throws {
        let model = board()
        let snap = model.snapshot
        #expect(await voiceOver(QueueRowCard(entry: snap.queue[0], model: model)).sorted() == ["Answer", "PR"])
        #expect(await voiceOver(QueueRowCard(entry: snap.queue[1], model: model)) == ["PR"])
        #expect(await voiceOver(QueueRowCard(entry: snap.queue[2], model: model)).isEmpty)
        #expect(await voiceOver(LaneRowCard(lane: snap.lanes[0], model: model)).sorted() == ["Answer", "PR"])
        #expect(await voiceOver(MergedRowCard(item: snap.recentDone[0], model: model)) == ["PR"])
        #expect(await voiceOver(EventRowCard(event: event("merged", #"{"pr":67}"#), model: model) {}) == ["PR"])
    }

    @Test func rowsOnIOS26ListTheSameActions() async throws {
        let model = board()
        let entry = try #require(model.snapshot.queue.first)
        let row = SnapRow(actions: model.actions(for: entry), model: model) { Text("drover-ui#51") }
        #expect(await voiceOver(row).sorted() == ["Answer", "PR"])
    }

    @Test func answerOpensTheQuestionAndSendsNothing() async throws {
        let model = board()
        let entry = try #require(model.snapshot.queue.first)
        _ = await voiceOver(QueueRowCard(entry: entry, model: model), run: "Answer")
        #expect(model.showRequests && model.focusedAskID == "ask-51-design")
        #expect(model.busyIDs.isEmpty && model.openAsks.contains { $0.id == "ask-51-design" })
    }

    @Test func theMacAppDoesNotSwipe() {
        #expect(!RowSwipe.supported && !EnvironmentValues().rowsSwipe)
    }
}
