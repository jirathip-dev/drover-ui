// Pets in Queue and Lanes rows, on widgets and in the Live Activity.
import AppKit
import DroverFFI
@testable import DroverUI
import ImageIO
import SwiftUI
import Testing
import WidgetKit

/// Draws `view` at its own size, and keeps the picture when `CAPTURES` names a folder.
@MainActor
func picture(of view: some View, named name: String) throws -> Data {
    let host = NSHostingView(rootView: view)
    host.frame = CGRect(origin: .zero, size: host.fittingSize)
    host.layoutSubtreeIfNeeded()
    let bitmap = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
    host.cacheDisplay(in: host.bounds, to: bitmap)
    let png = try #require(bitmap.representation(using: .png, properties: [:]))
    if let folder = ProcessInfo.processInfo.environment["CAPTURES"] {
        try png.write(to: URL(filePath: "\(folder)/apple-\(name).png"))
    }
    return png
}

private let agents = ["claude-acp", "antigravity-acp", "somebody-new", nil]

@MainActor private func board(rows: Int = 4) -> (BoardModel, ControlledBoardService) {
    var state = FixtureData.initialState
    state.snapshot.presentation = nil
    state.snapshot.asks = []
    state.snapshot.lanes = (0..<rows).map { index in
        FfiLaneInfo(
            name: "lane-\(index)", repo: "atlas", issue: UInt64(200 + index), role: "fix", state: "working", cwd: "/w",
            exit: nil, acp: agents[index % agents.count], account: nil, model: nil, effort: nil,
            since: FixtureData.now - 60, tokS: nil, rssBytes: nil, cpuPct: nil, branch: nil, prNumber: nil, isLive: true
        )
    }
    state.snapshot.queue = (0..<rows).map { index in
        FfiQueueEntry(
            repo: "atlas", issue: UInt64(200 + index), position: Int64(index), stage: .fix, round: 0, blockedBy: [],
            lane: "lane-\(index)", prNumber: 38, prUrl: nil, issueUrl: nil, title: "Import old recipes", headSha: nil,
            failedHeads: [], lastVerdict: nil, waiting: nil, updatedAt: FixtureData.now - 700, isSpike: false
        )
    }
    let service = ControlledBoardService(url: "https://pets.example", state: state)
    return (BoardModel(service: service, credentials: MemoryCredentials(), preferencesStore: MemoryPreferences()), service)
}

private struct Shared {
    let folder = FileManager.default.temporaryDirectory.appendingPathComponent("drover-pets-\(UUID().uuidString)")
    var path: String { folder.appendingPathComponent("fleet.json").path }

    init(updated: Int64, asks: Int, lanes: [(id: String, sheet: String?, act: FfiAct, icon: String, needs: Bool)]) throws {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let saved: [String: Any] = [
            "version": 1, "open_asks": asks, "active_lanes": lanes.count, "checking": 0, "alerts": 0,
            "updated_at": updated, "lanes_at": updated,
            "lanes": lanes.map { lane in
                ["id": lane.id, "sheet": lane.sheet as Any? ?? NSNull(), "row": petPose(act: lane.act, moving: false, ms: 0).row,
                 "icon": lane.icon, "needs": lane.needs] as [String: Any]
            },
        ]
        try JSONSerialization.data(withJSONObject: saved).write(to: folder.appendingPathComponent("fleet.json"))
    }

    var pictures: [String] {
        ((try? FileManager.default.contentsOfDirectory(atPath: folder.appendingPathComponent("pets").path)) ?? []).sorted()
    }

    func remove() { try? FileManager.default.removeItem(at: folder) }
}

@Suite("Pets")
@MainActor
struct PetTests {
    @Test func rowsSayTheirAgentAndKeepTheSpaceOfAMissingOne() {
        let (model, _) = board()
        for (index, name) in ["Claude", "Antigravity", "Somebody new", nil].enumerated() {
            let (entry, lane) = (model.snapshot.queue[index], model.snapshot.lanes[index])
            #expect(model.pet(for: entry)?.agent == name ?? "Drover, waiting")
            #expect(model.pet(for: lane)?.agent == name)
            for labels in [spoken(QueueRowCard(entry: entry, model: model)).labels, spoken(LaneRowCard(lane: lane, model: model)).labels] {
                let text = labels.joined(separator: "\n")
                #expect(name.map(text.contains) ?? !text.contains("Claude"), "\(text)")
            }
        }
        #expect(model.pet(for: model.snapshot.lanes[2])?.picture == FfiPicture(id: "horse", sheet: nil))
        let width = { (pet: FfiRowPet?) in NSHostingView(rootView: RowPet(model: model, pet: pet)).fittingSize }
        #expect(width(nil) == width(model.pet(for: model.snapshot.lanes[0])))
    }

    @Test func manyRowsReadEachPictureOnce() async throws {
        let (model, service) = board(rows: 200)
        let fox = FfiPicture(id: "fox", sheet: "/api/v1/pets/fox/sheet?v=1"), lost = FfiPicture(id: "lost", sheet: "/api/v1/pets/lost/sheet?v=1")
        service.petSheets = [try #require(fox.sheet): builtInPet(id: "bunny")]
        #expect(model.queuePictures.count == 3 && model.queuePictures.subtracting(model.lanePictures).map(\.id) == ["sheepdog"])
        await withTaskGroup(of: Void.self) { group in
            for _ in 0..<6 { group.addTask { await model.loadPets([fox, lost]) } }
        }
        await model.loadPets([fox, lost])
        #expect(service.petReads.sorted() == [fox.key, lost.key].sorted())
        #expect(model.art(for: lost)?.stance == PetArt(data: builtInPet(id: "horse"))?.stance)
    }

    @Test(arguments: ["horse", "sheepdog", "drop", "bunny"])
    func stillPicturesFitTheMemoryOfAWidget(id: String) throws {
        let art = try #require(PetArt(data: builtInPet(id: id)))
        for act in [FfiAct.idle, .failed, .waiting, .working, .reviewing] {
            let png = try #require(art.still(row: petPose(act: act, moving: false, ms: 0).row))
            let source = try #require(CGImageSourceCreateWithData(png as CFData, nil))
            let image = try #require(CGImageSourceCreateImageAtIndex(source, 0, nil))
            #expect(image.bytesPerRow * image.height * 6 < 1_000_000)
            #expect(png.count < 60_000 && png.count > 1_000, "\(id) \(act) \(png.count)")
        }
        #expect(art.still(row: 99) == nil)
    }

    @Test func theAppKeepsAPictureForEachPetOnAWidget() async throws {
        let sheet = "/api/v1/pets/fox/sheet?v=1"
        let shared = try Shared(updated: 1_000, asks: 1, lanes: [
            ("fox", sheet, .waiting, "code", true), ("lost", "/api/v1/pets/lost/sheet?v=1", .working, "fix", false),
            ("drop", nil, .reviewing, "review", false),
        ])
        defer { shared.remove() }
        let (model, service) = board()
        service.petSheets = [sheet: builtInPet(id: "bunny")]
        let glance = try #require(fleetGlance(path: shared.path, now: 1_060))
        service.setFleet(glance)
        var (reloads, redraws, drawn) = (0, 0, 0)
        let share = FleetShare(path: shared.path) { reloads += 1 }
        let publish = {
            share.publish(from: service, still: { drawn += 1; return await model.still($0, row: $1) }) { _, redraw in
                redraws += redraw ? 1 : 0
            }
            await share.settled()
        }
        await publish()
        #expect(drawn == 3 && (1...3).contains(redraws) && reloads == redraws + 1)
        let first = redraws
        #expect(shared.pictures.count == 3)
        for pet in glance.lanes {
            let kept = fleetPicture(path: shared.path, picture: pet.picture, row: pet.row)
            let standIn = fleetPicture(path: shared.path, picture: pet.picture.own, row: pet.row)
            #expect((kept ?? standIn) != nil && (kept == nil) == (pet.picture.id == "lost"))
        }
        await publish()
        #expect((redraws, drawn) == (first, 4))
        #expect(shared.pictures.count == 3)
        share.leave()
        await share.idle()
        #expect(shared.pictures.isEmpty && fleetGlance(path: shared.path, now: 1_060) == nil)
    }

    @Test func aPetGetsItsPictureBackAfterAnotherOneReplacedIt() async throws {
        let working = try Shared(updated: 1_000, asks: 0, lanes: [("drop", nil, .working, "code", false)])
        let waiting = try Shared(updated: 1_000, asks: 0, lanes: [("drop", nil, .waiting, "code", true)])
        let folder = try Shared(updated: 1_000, asks: 0, lanes: [])
        defer { [working, waiting, folder].forEach { $0.remove() } }
        let ((model, _), service) = (board(), ControlledBoardService())
        let share = FleetShare(path: folder.path) {}
        for state in [working, working, waiting, working, waiting] {
            try Data(contentsOf: URL(filePath: state.path)).write(to: URL(filePath: folder.path))
            let glance = try #require(fleetGlance(path: folder.path, now: 1_060)), pet = try #require(glance.lanes.first)
            service.setFleet(glance)
            share.publish(from: service, still: { await model.still($0, row: $1) }) { _, _ in }
            await share.settled()
            #expect(fleetPicture(path: folder.path, picture: pet.picture, row: pet.row) != nil)
            #expect(folder.pictures.count == 1)
        }
    }

    @Test func theLiveActivityHearsThatTheSamePetsWereReadAgain() async throws {
        var glance = fleetWatchGlance(
            path: nil, counters: FfiFleetCounters(openAsks: 0, activeLanes: 1, checking: 0, alerts: 0), now: 1_000
        )
        let (service, share) = (ControlledBoardService(), FleetShare(path: nil) {})
        var heard: [Bool] = []
        for at in [1_000, 1_000, 8_200, 8_200] as [Int64] {
            glance.updatedAt = at
            service.setFleet(glance)
            share.publish(from: service) { _, redraw in heard.append(redraw) }
            await share.idle()
        }
        #expect(heard == [false, false, true, false])
    }

    @Test func aSlowPictureHoldsUpNoNumberAndNoServerChange() async throws {
        let shared = try Shared(updated: 1_000, asks: 1, lanes: [
            ("fox", "/api/v1/pets/fox/sheet?v=1", .working, "code", false), ("drop", nil, .working, "code", false),
        ])
        defer { shared.remove() }
        let file = shared.folder.appendingPathComponent("fleet.json")
        let saved = try Data(contentsOf: file)
        let png = try #require(PetArt(data: builtInPet(id: "drop"))?.still(row: petPose(act: .working, moving: false, ms: 0).row))
        var glance = try #require(fleetGlance(path: shared.path, now: 1_060))
        let (gate, open) = AsyncStream.makeStream(of: Void.self)
        var (stalled, returned, asks) = (0, 0, [UInt64]())
        let share = FleetShare(path: shared.path) {}
        let publish = { (service: ControlledBoardService) in
            service.setFleet(glance)
            share.publish(from: service, still: { picture, _ in
                if picture.sheet != nil {
                    stalled += 1
                    await Task { for await _ in gate {} }.value
                    returned += 1
                }
                return FleetStill(picture: picture, png: png)
            }) { counters, _ in asks.append(counters.openAsks) }
        }
        let service = ControlledBoardService()
        publish(service)
        for _ in 0..<2_000 where shared.pictures.isEmpty || stalled == 0 { await Task.yield() }
        await share.idle()
        #expect(stalled == 1 && shared.pictures.count == 1)

        glance.counters.openAsks = 9
        publish(service)
        await share.idle()
        #expect(asks.last == 9 && stalled == 1)
        share.record(FfiFleetCounters(openAsks: 4, activeLanes: 2, checking: 0, alerts: 0))
        await share.idle()
        #expect(fleetGlance(path: shared.path, now: 1_060)?.counters.openAsks == 4)

        share.leave()
        await share.idle()
        #expect(returned == 0 && shared.pictures.isEmpty && !FileManager.default.fileExists(atPath: file.path))

        try saved.write(to: file)
        glance.lanes = []
        publish(ControlledBoardService(url: "https://server-b.example"))
        await share.idle()
        let told = asks.count
        open.finish()
        for _ in 0..<2_000 where returned == 0 { await Task.yield() }
        for _ in 0..<20 { await Task.yield() }
        await share.settled()
        #expect(returned == 1 && asks.count == told && shared.pictures.isEmpty)
    }

    @Test func aLiveActivityWithoutLanesTellsTheAgeOfTheNeedsItKeeps() throws {
        let counters = FfiFleetCounters(openAsks: 0, activeLanes: 0, checking: 0, alerts: 0)
        var glance = fleetWatchGlance(path: nil, counters: counters, now: 1_000)
        glance.needs = 2
        let said = { spoken(FleetWatchCard(glance: glance, path: nil, old: false)).labels.contains { $0.hasPrefix("Updated") } }
        #expect(!said())
        glance.keepsBoard = true
        #expect(said())
    }

    @Test func aLaneRowKeepsTheAccountBesideThePet() throws {
        var state = FixtureData.initialState
        let lane = try #require(state.snapshot.lanes.first)
        let signal = FfiSignal(icon: .code, tone: .blue, label: "Building", word: nil)
        let row = FfiLaneRow(
            phase: FfiPhase(icon: .code, tone: .ok, rhythm: .wave, cycleMs: 900), signal: signal, name: lane.name, title: "Import",
            reference: "atlas#1", state: "running", tone: .ok, section: "working", moving: false, reason: nil,
            details: [FfiLaneField(label: "codex/work", tone: .muted, icon: .codex, detailOnly: false, spoken: nil, agent: true)],
            pet: nil, pr: nil, prUrl: nil
        )
        state.snapshot.presentation = FfiPresentation(
            activeRepos: [], summary: [0, 0, 0, 0], blocked: 0, lanes: [row], entries: [], graph: [], pulls: [], epics: [], slots: []
        )
        let model = BoardModel(
            service: ControlledBoardService(state: state), credentials: MemoryCredentials(), preferencesStore: MemoryPreferences()
        )
        #expect(spoken(LaneRowCard(lane: lane, model: model)).labels.joined(separator: "\n").contains("codex/work"))
    }

    @Test(arguments: ["needs", "calm", "old", "quiet", "empty", "sample"])
    func everyWidgetDrawsInLightDarkAndTinted(state: String) throws {
        let now: Int64 = 1_000_000
        let lanes: [(id: String, sheet: String?, act: FfiAct, icon: String, needs: Bool)] = [
            ("sheepdog", nil, .waiting, "code", true), ("horse", nil, .working, "code", false),
            ("drop", nil, .reviewing, "review", false), ("bunny", nil, .working, "fix", false),
            ("horse", nil, .reviewing, "check", false), ("drop", nil, .working, "code", false),
        ]
        let calm = lanes.map { ($0.id, $0.sheet, $0.act, $0.icon, false) }
        let shared = try Shared(
            updated: state == "old" ? now - 7_300 : now - 60, asks: ["needs", "old"].contains(state) ? 2 : 0,
            lanes: state == "quiet" ? [] : state == "calm" ? calm : lanes
        )
        defer { shared.remove() }
        let sample = state == "sample", path = sample ? nil : shared.path
        let glance = state == "empty" ? nil : sample ? FfiFleetGlance.sample() : fleetGlance(path: shared.path, now: now)
        for pet in glance?.lanes ?? [] where !sample {
            let png = try #require(PetArt(data: builtInPet(id: pet.picture.id))?.still(row: pet.row))
            try keepFleetPicture(path: shared.path, picture: pet.picture, row: pet.row, png: png)
        }
        if state == "old" { #expect(glance?.stale == true && glance?.age == "2h") }
        for scheme in [ColorScheme.light, .dark] {
            for mode in [WidgetRenderingMode.fullColor, .accented, .vibrant] {
                let faces = VStack(alignment: .leading, spacing: 12) {
                    HStack(alignment: .top, spacing: 12) {
                        FleetHome(glance: glance, path: path, wide: false).face(158, 158, inset: 16)
                        FleetHome(glance: glance, path: path, wide: true).face(338, 158, inset: 16)
                    }
                    HStack(spacing: 12) {
                        FleetAccessory(glance: glance, path: path, shape: .circular).face(72, 72, inset: 4)
                        FleetAccessory(glance: glance, path: path, shape: .rectangular).face(160, 72, inset: 0)
                        FleetAccessory(glance: glance, path: path, shape: .inline).face(200, 26, inset: 0)
                    }
                    if let glance {
                        FleetWatchCard(glance: glance, path: path, old: state == "old").padding().face(370, nil, inset: 0)
                        HStack(spacing: 24) {
                            ForEach([FleetIsland.Side.leading, .trailing, .alone], id: \.self) {
                                FleetIsland(glance: glance, path: path, side: $0).frame(minHeight: 28)
                            }
                        }
                    }
                }
                .padding()
                .fleetLook()
                .environment(\.widgetRenderingMode, mode)
                .environment(\.colorScheme, scheme)
                .background(scheme == .dark ? Color.black : Color(white: 0.92))
                let name = "widgets-\(state)-\(scheme == .dark ? "dark" : "light")-\(mode)"
                #expect(try picture(of: faces, named: name).count > 3_000)
            }
        }
    }

    @Test(arguments: ["sheepdog", "bunny"]) func eachQueueRowWithoutAnAgentSaysItsStateOnce(pet: String) async throws {
        let look = FfiPicture(id: pet, sheet: nil)
        let rows: [(FfiIssueStage, String?, FfiMark?, word: String?, reason: String?, says: String)] = [
            (.fix, nil, nil, nil, nil, "Fixing"),
            (.checking, "Checking", .checking, "Checking", nil, "Checking, running"),
            (.fix, "heavy build slot busy", .waiting, nil, "heavy build slot busy", "heavy build slot busy"),
            (.parked, "Parked", .held, "Parked", "Blocked by #174", "Parked"),
            (.waitingAsk, "Needs you", .needsYou, "Needs you", nil, "Needs you"),
            (.queued, nil, nil, nil, "in-flight cap reached", "in-flight cap reached"),
        ]
        var state = FixtureData.initialState
        state.snapshot.queue = rows.enumerated().map { index, row in
            FfiQueueEntry(
                repo: "cooee", issue: UInt64(180 + index), position: Int64(index), stage: row.0, round: 0, blockedBy: [], lane: nil,
                prNumber: row.0 == .queued ? nil : UInt64(220 + index), prUrl: nil, issueUrl: nil,
                title: "feat(connectors): connect, choose accounts", headSha: nil, failedHeads: [], lastVerdict: nil, waiting: nil,
                updatedAt: FixtureData.now - 60, isSpike: false
            )
        }
        let entries = zip(state.snapshot.queue, rows).map { entry, row in
            let stage = stageSignal(stage: entry.stage)
            let moving = row.2 == nil && entry.stage == .fix || row.2 == .checking
            let machine = FfiBadge(caption: "Runs on", label: "Mini", icon: .host, spoken: "Runs on Mini, host machine")
            let status = FfiQueueStatus(
                signal: FfiSignal(icon: stage.icon, tone: stage.tone, label: stage.label + (moving ? ", running" : ""), word: row.word),
                label: stage.label, phase: FfiPhase(icon: stage.icon, tone: stage.tone, rhythm: .steps, cycleMs: 1350), moving: moving,
                reason: row.reason, reasonTone: .muted, started: nil, machine: row.2 == .checking ? machine : nil
            )
            let drover = row.2.map { mark in
                let act: FfiAct = mark == .checking ? .reviewing : mark == .needsYou ? .waiting : .idle
                return FfiRowPet(picture: look, agent: "Drover", act: act, moving: !markLook(mark: mark).dim, mark: mark)
            }
            let agent = FfiRowPet(
                picture: FfiPicture(id: pet == "sheepdog" ? "horse" : pet, sheet: nil), agent: "Claude", act: .working, moving: true, mark: nil
            )
            return FfiQueueRow(
                repo: entry.repo, issue: entry.issue, inProgress: entry.stage != .queued, rank: nil, repoRank: nil, pending: [], completed: [],
                unknown: [], checksRunning: moving, status: status, checks: nil, waitReason: nil, prWait: false, tone: stage.tone,
                steps: [], search: "", verdicts: [], rowStatus: status, pet: entry.stage == .queued ? nil : drover ?? agent
            )
        }
        state.snapshot.presentation = FfiPresentation(
            activeRepos: ["cooee"], summary: [0, 0, 0, 0], blocked: 0, lanes: [], entries: entries, graph: [], pulls: [], epics: [], slots: []
        )
        let model = BoardModel(
            service: ControlledBoardService(state: state), credentials: MemoryCredentials(), preferencesStore: MemoryPreferences()
        )
        await model.loadPets(model.queuePictures)
        for (entry, row) in zip(state.snapshot.queue, rows) {
            let card = QueueRowCard(entry: entry, model: model)
            let text = spoken(card).labels.joined(separator: "\n")
            #expect(text.components(separatedBy: row.says).count == 2, "\(text)")
            #expect(text.contains("Drover") == (row.2 != nil), "\(text)")
        }
        let heights = Set(state.snapshot.queue.prefix(5).map { spoken(QueueRowCard(entry: $0, model: model)).height })
        #expect(try #require(heights.max()) - #require(heights.min()) < 8, "\(heights)")
        for scheme in [SchemeID.cleanLight, .cleanDark] {
            for size in [DynamicTypeSize.large, .xxxLarge] {
                let dark = scheme == .cleanDark, look = Look(scheme: scheme, still: true)
                let view = VStack(spacing: 0) {
                    ForEach(state.snapshot.queue) { QueueRowCard(entry: $0, model: model, last: $0.stage == .queued) }
                }
                .softCard(look).padding(12).background(look.palette.background)
                .environment(\.look, look).environment(\.horizontalSizeClass, .compact).environment(\.dynamicTypeSize, size)
                .environment(\.colorScheme, dark ? .dark : .light).frame(width: 390)
                let name = "marks-\(pet)-\(size == .large ? "phone" : "large")-\(dark ? "dark" : "light")"
                #expect(try picture(of: view, named: name).count > 4_000)
            }
        }
    }

    @Test(arguments: ["queue", "lanes"]) func rowsDrawInLightAndDark(tab: String) async throws {
        let (model, _) = board()
        await model.loadPets(model.queuePictures)
        for scheme in [SchemeID.cleanLight, .cleanDark] {
            let dark = scheme == .cleanDark
            for size in [UserInterfaceSizeClass.compact, .regular] {
                let view = Group { if tab == "queue" { QueueView(model: model) } else { LanesView(model: model) } }
                    .environment(\.look, Look(scheme: scheme, still: true)).environment(\.horizontalSizeClass, size)
                    .environment(\.colorScheme, dark ? .dark : .light)
                    .frame(width: size == .compact ? 390 : 900, height: 560)
                let name = "\(tab)-\(size == .compact ? "phone" : "wide")-\(dark ? "dark" : "light")"
                #expect(try picture(of: view, named: name).count > 4_000)
            }
        }
    }
}

extension View {
    @MainActor fileprivate func face(_ width: CGFloat, _ height: CGFloat?, inset: CGFloat) -> some View {
        padding(inset).frame(width: width, height: height)
            .background(.background, in: .rect(cornerRadius: 20))
    }
}
