import AppKit
import DroverFFI
@testable import DroverUI
import Foundation
import SwiftUI
import Testing

private func crew(_ count: Int) -> [FfiLaneInfo] {
    let agents = ["claude-acp", "antigravity-acp", "codex-acp"], roles = ["fix", "impl", "review", "checks"]
    return (0..<count).map { index in
        FfiLaneInfo(
            name: "lane-\(index)", repo: "atlas", issue: UInt64(200 + index), role: roles[index % 4], state: "working",
            cwd: "/w", exit: nil, acp: agents[index % 3], account: nil, model: nil, effort: nil, since: FixtureData.now - 60,
            tokS: nil, rssBytes: nil, cpuPct: nil, branch: nil, prNumber: nil, isLive: true
        )
    }
}

private func ask(_ issue: UInt64) -> FfiAskRecord {
    FfiAskRecord(
        id: "q\(issue)", repo: "atlas", issue: issue, kind: "question", question: "Keep the old import format?",
        options: ["yes", "no"], status: "open", answer: nil, answeredBy: nil, createdAt: FixtureData.now - 40,
        answeredAt: nil, images: []
    )
}

private func state(
    lanes: Int, asks: [FfiAskRecord] = [], stale: Bool = false, connection: FfiConnectionState = .live, revision: UInt64 = 1,
    edit: (inout FfiOverview) -> Void = { _ in }
) -> FfiBoardState {
    var snapshot = FixtureData.initialState.snapshot
    snapshot.lanes = crew(lanes)
    snapshot.asks = asks
    snapshot.queue = []
    var overview = overviewSample(lanes: snapshot.lanes, asks: asks, now: FixtureData.now)
    edit(&overview)
    snapshot.presentation = FfiPresentation(
        activeRepos: ["atlas"], summary: [0, 0, 0, 0], blocked: 0, lanes: [], entries: [], graph: [], pulls: [], epics: [],
        slots: [], bundles: [], overview: overview
    )
    return FfiBoardState(
        revision: revision, connection: connection, snapshot: snapshot, stale: stale, refreshNeeded: false, lastError: nil,
        sseReconnects: 0, lastEventId: nil
    )
}

@MainActor private func board(_ state: FfiBoardState) -> (BoardModel, ControlledBoardService) {
    let service = ControlledBoardService(url: "https://fleet.example", state: state)
    return (BoardModel(service: service, credentials: MemoryCredentials(), preferencesStore: MemoryPreferences()), service)
}

@MainActor private func headline(_ model: BoardModel) -> FfiHeadline {
    overviewHeadline(
        screen: model.overview, fresh: model.fresh(at: .now), connection: model.boardState.connection, now: FixtureData.now
    )
}

@Test(arguments: [(0, 0, 0), (1, 1, 0), (8, 8, 0), (30, 23, 7)])
@MainActor func eachWorkingLaneIsAPetUntilTheCountTakesOver(lanes: Int, pets: Int, more: UInt64) {
    let (model, _) = board(state(lanes: lanes))
    #expect(model.selectedTab == .fleet)
    #expect(model.overview.lanes.count == pets)
    #expect(model.overview.more == more)
    #expect(model.overview.quiet == (lanes == 0 ? "No lanes working" : nil))
    #expect(headline(model).title == "All good")
}

@Test @MainActor func petsShowTheStateOfTheirLane() throws {
    let (model, _) = board(state(lanes: 8, asks: [ask(207)]))
    #expect(model.overview.lanes.map(\.act) == [.working, .working, .reviewing, .reviewing, .working, .working, .reviewing, .waiting])
    #expect(model.overview.lanes.filter(\.needs).map(\.lane) == ["lane-7"])
    #expect(headline(model) == FfiHeadline(title: "Needs a look", detail: "1 thing"))
    _ = model.open(.lane(name: "lane-7"))
    #expect(model.selectedLane?.name == "lane-7")
    _ = model.open(try #require(model.overview.items.first).opens)
    #expect(model.showRequests)
}

@Test(arguments: [(true, FfiConnectionState.live, "Out of date"), (false, .reconnecting, "Out of date"), (false, .offline, "Offline")])
@MainActor func oldDataIsNeverAllGood(stale: Bool, connection: FfiConnectionState, title: String) {
    let (model, _) = board(state(lanes: 1, stale: stale, connection: connection))
    #expect(headline(model).title == title)
}

@Test @MainActor func serverPicturesWinAndAMissingOneFallsBackUntilTheBoardReturns() async throws {
    let fox = FfiPicture(id: "fox", sheet: "/api/v1/pets/fox/sheet?v=1"), lost = FfiPicture(id: "drop", sheet: "/api/v1/pets/drop/sheet?v=1")
    let live = state(lanes: 2)
    let (model, service) = board(live)
    service.petSheets = [try #require(fox.sheet): builtInPet(id: "bunny")]
    await model.loadPets([fox, lost, FfiPicture(id: "horse", sheet: nil)])
    #expect(model.art(for: fox) != nil)
    #expect(model.petArt.keys.contains(lost.key) && model.petArt[lost.key]??.stance == nil)
    #expect(model.art(for: lost)?.stance == model.petArt["drop"]??.stance)
    #expect(model.art(for: lost) != nil)

    service.petSheets[lost.key] = builtInPet(id: "drop")
    let round = model.petRound
    service.setRefreshHandler { _, _ in state(lanes: 2, connection: .offline, revision: 2) }
    await model.refresh()
    #expect(headline(model).title == "Offline")
    service.setRefreshHandler { _, _ in state(lanes: 2, revision: 3) }
    await model.refresh()
    #expect(model.petRound == round + 1)
    await model.loadPets([lost])
    #expect(model.petArt[lost.key]??.stance.fit != nil)
}

@Test func onlyPetPicturesAreRead() {
    #expect(PetArt(data: FixtureData.samplePngData) == nil)
    #expect(PetArt(data: Data()) == nil)
    for id in ["horse", "sheepdog", "drop", "bunny"] {
        let art = PetArt(data: builtInPet(id: id))
        #expect(art?.cell(petPose(act: .waiting, moving: true, ms: 1700)) != nil, "\(id)")
    }
}

@Test(arguments: [0, 1, 8, 30]) @MainActor func theFleetScreenDrawsInLightAndDark(lanes: Int) async throws {
    let since = FixtureData.now - 700
    let (model, _) = board(state(lanes: lanes, asks: lanes == 8 ? [ask(207)] : []) { screen in
        guard lanes == 30 else { return }
        screen.items = (0..<3).map { index in
            FfiNeedRow(
                id: "\(index)", reference: "atlas#20\(index)", title: "Import old recipes", state: "Stuck", pr: 38, since: since,
                picture: FfiPicture(id: "sheepdog", sheet: nil), opens: index == 0 ? .nothing : .lane(name: "lane-\(index)")
            )
        }
    })
    await model.loadPets(Set(model.overview.lanes.map(\.picture) + model.overview.items.map(\.picture)))
    for scheme in [SchemeID.cleanLight, .cleanDark] {
        let dark = scheme == .cleanDark
        let view = FleetView(model: model).environment(\.look, Look(scheme: scheme, still: true))
            .environment(\.colorScheme, dark ? .dark : .light).frame(width: 390, height: 760)
        let host = NSHostingView(rootView: view)
        host.frame = CGRect(x: 0, y: 0, width: 390, height: 760)
        host.layoutSubtreeIfNeeded()
        let bitmap = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: bitmap)
        let png = try #require(bitmap.representation(using: .png, properties: [:]))
        #expect(png.count > 4_000)
        if let folder = ProcessInfo.processInfo.environment["CAPTURES"] {
            try png.write(to: URL(filePath: "\(folder)/apple-\(lanes)-\(dark ? "dark" : "light").png"))
        }
    }
}
