// Tests for the Active, All and single repository filter shared by Queue, Lanes and Events.
import DroverFFI
@testable import DroverUI
import Foundation
import SwiftUI
import Testing

private let repoNames = ["app", "busy", "off"]

private func repo(_ name: String, paused: Bool) -> FfiRepoStatus {
    FfiRepoStatus(
        name: name, provider: "anvil", slug: name, integration: "staging", paused: paused, autoRecovery: true,
        recoveryActive: false, inFlight: 0, effectiveCap: 2, configuredCap: 2, queued: 1, openAsks: 0,
        webUrl: "", maxRounds: 5, heavy: false
    )
}

private func event(_ seq: Int64, _ repo: String, _ kind: String) -> FfiEventRecord {
    FfiEventRecord(seq: seq, ts: FixtureData.now, repo: repo, issue: nil, kind: kind, actor: "drover", dataJson: "{}")
}

/// Fixture rows moved onto three repositories: unpaused `app`, paused `busy` and `off`.
private func fleet(paused: Set<String> = ["busy", "off"], live: Set<String> = ["app", "busy"]) throws -> FfiBoardState {
    let base = FixtureData.initialState.snapshot
    let status = try #require(base.status)
    let entry = try #require(base.queue.first), lane = try #require(base.lanes.first { $0.isLive })
    let done = try #require(base.recentDone.first), ask = try #require(base.asks.first)
    let snapshot = FfiBoardSnapshot(
        fetchedAt: base.fetchedAt,
        status: FfiStatusSnapshot(
            now: status.now, heavy: status.heavy, heavyInFlight: 0, heavyCap: 1,
            repos: repoNames.map { repo($0, paused: paused.contains($0)) }, activeLanes: [], openAsks: [],
            recentEvents: [], recentDone: [], accounts: []
        ),
        stats: base.stats,
        queue: repoNames.map { name in var next = entry; next.repo = name; return next },
        recentDone: repoNames.map { name in var next = done; next.repo = name; return next },
        doneHours: base.doneHours,
        lanes: repoNames.map { name in
            var next = lane
            next.name = "lane-\(name)"
            next.repo = name
            next.state = live.contains(name) ? "waiting-approval" : "exited"
            next.isLive = live.contains(name)
            return next
        },
        asks: { var next = ask; next.repo = "off"; next.status = "open"; return [next] }(),
        events: [event(14, "", "housekeep"), event(13, "app", "spawned"), event(12, "busy", "spawned"), event(11, "off", "lane-failed")],
        issues: [], setup: nil, jobs: nil
    )
    return FfiBoardState(
        revision: 1, connection: .live, snapshot: snapshot, stale: false, refreshNeeded: false, lastError: nil,
        sseReconnects: 0, lastEventId: nil
    )
}

@MainActor private func board(_ state: FfiBoardState, prefs: MemoryPreferences = MemoryPreferences()) -> BoardModel {
    BoardModel(service: FixtureBoardService(state: state), credentials: MemoryCredentials(), preferencesStore: prefs)
}

/// Repositories on Queue, after checking that Merged, Lanes and Events show the same ones.
@MainActor private func shown(_ model: BoardModel) -> [String] {
    let queue = model.filteredQueue.map(\.repo).sorted()
    #expect(model.filteredRecentDone.map(\.repo).sorted() == queue)
    #expect(model.filteredLanes.compactMap(\.repo).sorted() == queue)
    #expect(model.filteredEvents.map(\.repo).filter { !$0.isEmpty }.sorted() == queue)
    return queue
}

@Test @MainActor func everyTabShowsTheSameReposForEachChoice() throws {
    let model = board(try fleet())
    #expect(model.repoFilter == .active)
    #expect(shown(model) == ["app", "busy"])
    #expect(model.filteredEvents.contains { $0.repo.isEmpty })
    #expect(model.repoView.notice()?.text == "1 paused repo hidden")
    model.repoFilter = .all
    #expect(shown(model) == repoNames)
    #expect(model.repoView.notice() == nil)
    model.repoFilter = .one("off")
    #expect(shown(model) == ["off"])
    for tab in BoardTab.allCases {
        model.selectedTab = tab
        #expect(model.repoFilter == .one("off"))
    }
}

@Test @MainActor func aFreshStartShowsActiveReposWhateverWasChosenBefore() throws {
    let prefs = MemoryPreferences()
    for choice in [FfiRepoFilter.all, .one("off")] {
        let model = board(try fleet(), prefs: prefs)
        #expect(model.repoFilter == .active)
        model.repoFilter = choice
        model.preferences.groupByRepo.toggle()
    }
    #expect(board(try fleet(), prefs: prefs).repoFilter == .active)
}

@Test @MainActor func pausingHidesARepoAndResumingBringsItBack() async throws {
    let model = board(try fleet(paused: ["busy"]))
    #expect(shown(model) == repoNames)
    await model.toggleRepoPause(try #require(model.repoStatus(named: "off")))
    #expect(shown(model) == ["app", "busy"])
    await model.toggleRepoPause(try #require(model.repoStatus(named: "off")))
    #expect(shown(model) == repoNames)
}

@Test @MainActor func aPausedRepoLeavesTheActiveViewWhenItsLastLaneEnds() throws {
    #expect(shown(board(try fleet())) == ["app", "busy"])
    #expect(shown(board(try fleet(live: ["app"]))) == ["app"])
}

@Test @MainActor func asksOnHiddenReposAreStillCountedAndListed() throws {
    let model = board(try fleet())
    #expect(!model.repoView.shows(repo: "off"))
    #expect(model.allOpenAsksCount == 1)
    #expect(model.openAsks.map(\.repo) == ["off"])
}

@Test @MainActor func aFleetWithoutActiveReposOffersAllOfThem() throws {
    let model = board(try fleet(paused: Set(repoNames), live: []))
    let notice = try #require(model.repoView.notice())
    #expect(notice.noneActive)
    #expect(notice.text == "No active repos · 3 paused repos hidden")
    #expect(notice.action == "Show all")
    #expect(shown(model).isEmpty)
    model.repoFilter = .all
    #expect(shown(model) == repoNames)
}

@Test @MainActor func fleetActionsFromActiveReposSayAllRepos() async throws {
    let model = board(try fleet())
    #expect(repoFilterLabel(filter: model.repoFilter) == "Active repos")
    #expect(model.actionScope == "All repos")
    #expect(model.selectedRepo == nil)
    await model.drive(repo: model.selectedRepo)
    #expect(model.toast?.text.hasPrefix("Drive All repos:") == true)
    model.repoFilter = .one("app")
    #expect(model.actionScope == "app")
    #expect(model.selectedRepo == "app")
}

@Test @MainActor func hiddenReposLineRendersOnEveryTab() throws {
    for state in [try fleet(), try fleet(paused: Set(repoNames), live: [])] {
        let model = board(state)
        for view in [AnyView(QueueView(model: model)), AnyView(LanesView(model: model)), AnyView(EventsView(model: model))] {
            let renderer = ImageRenderer(content: view.frame(width: 390, height: 844))
            #expect(renderer.cgImage != nil)
        }
    }
}
