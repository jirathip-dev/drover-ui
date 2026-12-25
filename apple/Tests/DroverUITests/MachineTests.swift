// Machines, check slots and repository hosts as the Apple views show them.
import AppKit
import DroverFFI
@testable import DroverUI
import SwiftUI
import Testing

private let mini = FfiBadge(caption: "Runs on", label: "Mini", icon: .host, spoken: "Runs on Mini, host machine")
private let nimbus = FfiBadge(
    caption: "Runs on", label: "Nimbus North", icon: .cloud, spoken: "Runs on Nimbus North, cloud machine"
)
private let rack = FfiBadge(caption: "Runs on", label: "Rack 9", icon: nil, spoken: "Runs on Rack 9")
private let building = FfiSignal(icon: .code, tone: .blue, label: "Building", word: nil)
private let phase = FfiPhase(icon: .code, tone: .ok, rhythm: .wave, cycleMs: 900)

private func queueRow(_ entry: FfiQueueEntry, _ machine: FfiBadge?) -> FfiQueueRow {
    let status = FfiQueueStatus(
        signal: building, label: "Building", phase: phase, moving: false, reason: "Last review failed", reasonTone: .bad,
        started: nil, machine: machine
    )
    return FfiQueueRow(
        repo: entry.repo, issue: entry.issue, inProgress: true, rank: 1, repoRank: 1, pending: [], completed: [],
        unknown: [], checksRunning: false,
        status: status,
        checks: nil, waitReason: nil, prWait: false, tone: .ok, steps: [], search: "", verdicts: [], rowStatus: status
    )
}

private func laneRow(_ lane: FfiLaneInfo, _ machine: FfiBadge?) -> FfiLaneRow {
    let role = FfiLaneField(label: "impl", tone: .ok, icon: nil, detailOnly: false, spoken: nil, agent: false)
    let on = machine.map {
        FfiLaneField(label: $0.label, tone: .muted, icon: $0.icon, detailOnly: false, spoken: $0.spoken, agent: false)
    }
    return FfiLaneRow(
        phase: phase, signal: building, name: lane.name, title: "A long lane title that has to be cut on a phone",
        reference: "drover-ui#51", state: "running", tone: .ok, section: "working", moving: false, reason: nil,
        details: [role] + [on].compactMap(\.self), pet: nil, pr: lane.prNumber, prUrl: nil
    )
}

@MainActor
private func board(_ machine: FfiBadge?, slots: [FfiSlotCount] = []) -> BoardModel {
    let base = FixtureData.initialState
    let snap = base.snapshot
    let presentation = FfiPresentation(
        activeRepos: [], summary: [0, 0, 0, 0], blocked: 0,
        lanes: snap.lanes.prefix(1).map { laneRow($0, machine) },
        entries: snap.queue.prefix(1).map { queueRow($0, machine) },
        graph: [], pulls: [], epics: [], slots: slots
    )
    let state = FfiBoardState(
        revision: 1, connection: .live,
        snapshot: FfiBoardSnapshot(
            fetchedAt: snap.fetchedAt, status: snap.status, stats: snap.stats, queue: snap.queue,
            recentDone: snap.recentDone, doneHours: snap.doneHours, lanes: snap.lanes, asks: snap.asks,
            events: snap.events, issues: snap.issues, setup: snap.setup, jobs: snap.jobs, presentation: presentation
        ),
        stale: false, refreshNeeded: false, lastError: nil, sseReconnects: 0, lastEventId: nil
    )
    return BoardModel(
        service: FixtureBoardService(state: state), isDemoMode: true, credentials: MemoryCredentials(),
        preferencesStore: MemoryPreferences()
    )
}

@MainActor
private func board(_ lane: FfiLaneInfo, presented: Bool) -> BoardModel {
    let base = FixtureData.initialState.snapshot
    let row = FfiLaneRow(
        phase: phase, signal: building, name: lane.name, title: "A lane", reference: "atlas#7", state: "running",
        tone: .ok, section: "working", moving: false, reason: nil, details: [laneModel(lane: lane)].compactMap(\.self),
        pet: nil, pr: nil, prUrl: nil
    )
    let presentation = FfiPresentation(
        activeRepos: ["atlas"], summary: [0, 0, 0, 0], blocked: 0, lanes: [row], entries: [], graph: [], pulls: [],
        epics: [], slots: []
    )
    let snapshot = FfiBoardSnapshot(
        fetchedAt: base.fetchedAt, status: base.status, stats: base.stats, queue: [], recentDone: [], doneHours: 24,
        lanes: [lane], asks: [], events: [], issues: [], setup: nil, jobs: nil,
        presentation: presented ? presentation : nil
    )
    return BoardModel(
        service: FixtureBoardService(state: FfiBoardState(
            revision: 1, connection: .live, snapshot: snapshot, stale: false, refreshNeeded: false, lastError: nil,
            sseReconnects: 0, lastEventId: nil
        )),
        isDemoMode: true, credentials: MemoryCredentials(), preferencesStore: MemoryPreferences()
    )
}

/// Every label VoiceOver would read in `view` at an iPhone's row width, and the height it needs.
/// SwiftUI builds its accessibility tree only once an assistive app has announced itself, so this does that first.
@MainActor
func spoken(_ view: some View, size: DynamicTypeSize = .large) -> (labels: [String], height: CGFloat) {
    let flag = "AXEnhancedUserInterface"
    NSApplication.shared.perform(Selector(("accessibilitySetValue:forAttribute:")), with: true, with: flag)
    let host = NSHostingView(rootView: view.environment(\.dynamicTypeSize, size)
        .environment(\.horizontalSizeClass, .compact).frame(width: 358))
    host.frame = CGRect(origin: .zero, size: host.fittingSize)
    let window = NSWindow(contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = host
    defer { window.close() }
    host.layoutSubtreeIfNeeded()
    window.displayIfNeeded()
    func walk(_ node: Any, _ depth: Int) -> [String] {
        guard depth < 30, let node = node as? NSObject else { return [] }
        let own = ["accessibilityLabel", "accessibilityValue"].filter { node.responds(to: Selector($0)) }
            .compactMap { node.value(forKey: $0) as? String }
        let children = node.value(forKey: "accessibilityChildren") as? [Any] ?? []
        return own + children.flatMap { walk($0, depth + 1) }
    }
    return (walk(host, 0), host.fittingSize.height)
}

@Suite("Machines and hosts")
@MainActor
struct MachineTests {
    @Test(arguments: [mini, nimbus, rack, nil] as [FfiBadge?])
    func rowsNameTheMachineOnlyWhenTheServerDoes(machine: FfiBadge?) throws {
        let model = board(machine)
        let entry = try #require(model.snapshot.queue.first)
        let lane = try #require(model.snapshot.lanes.first)
        for size in [DynamicTypeSize.large, .accessibility3] {
            for text in [
                spoken(QueueRowCard(entry: entry, model: model), size: size).labels.joined(separator: "\n"),
                spoken(LaneRowCard(lane: lane, model: model), size: size).labels.joined(separator: "\n"),
            ] {
                #expect(text.contains("drover-ui#51"))
                #expect(text.contains(machine?.spoken ?? "Runs on") == (machine != nil), "\(text)")
            }
        }
    }

    @Test func aLongMachineNameKeepsRowsOnOneLine() throws {
        let name = String(repeating: "Extremely long machine ", count: 6)
        let long = board(FfiBadge(caption: "Runs on", label: name, icon: .cloud, spoken: "Runs on \(name)"))
        let short = board(mini)
        let entry = try #require(long.snapshot.queue.first)
        let lane = try #require(long.snapshot.lanes.first)
        #expect(spoken(LaneHeading(lane: lane, model: long)).labels.joined().contains("Runs on \(name)"))
        #expect(spoken(QueueRowCard(entry: entry, model: long)).height
            == spoken(QueueRowCard(entry: entry, model: short)).height)
        #expect(spoken(LaneHeading(lane: lane, model: long)).height
            == spoken(LaneHeading(lane: lane, model: short)).height)
    }

    @Test func aLaneShowsAndFindsItsModelByOneRule() throws {
        let long = String(repeating: "zephyr-", count: 30)
        for (id, name, label, full) in [
            ("zephyr", "Breeze 12", "Breeze 12", "Breeze 12 · zephyr"),
            ("zephyr-12", "Breeze", "zephyr-12", "zephyr-12 · Breeze"),
            ("zephyr", nil, "zephyr", nil),
            (long, long + "12", long + "12", "\(long)12 · \(long)"),
            (nil, "Breeze 12", nil, nil),
        ] as [(String?, String?, String?, String?)] {
            let lane = FfiLaneInfo(
                name: "drv-1", repo: "atlas", issue: 7, role: "impl", state: "running", cwd: "/w", exit: nil,
                acp: nil, account: nil, model: id, effort: nil, since: nil, tokS: nil, rssBytes: nil,
                cpuPct: nil, branch: nil, prNumber: nil, isLive: true, modelName: name
            )
            #expect(laneModel(lane: lane)?.label == label)
            #expect(laneModel(lane: lane)?.full == full)
            for presented in [false, true] {
                let model = board(lane, presented: presented)
                for size in [DynamicTypeSize.large, .accessibility3] {
                    let detail = spoken(LaneHeading(lane: lane, model: model, expanded: true), size: size)
                    let row = spoken(LaneHeading(lane: lane, model: model), size: size)
                    let text = detail.labels.joined(separator: "\n")
                    #expect(text.contains(full ?? label ?? "Breeze") == (label != nil), "\(text)")
                    if presented, size == .large { #expect(row.height < 80) }
                }
                for text in [id, id == nil ? nil : name].compactMap(\.self) {
                    model.searchText = text.uppercased()
                    #expect(model.filteredLanes.map(\.name) == ["drv-1"], "\(text)")
                }
                model.searchText = "gale"
                #expect(model.filteredLanes.isEmpty)
            }
        }
    }

    @Test func laneSearchFindsAMachineByName() {
        let model = board(nimbus)
        model.searchText = "nimbus"
        #expect(model.filteredLanes.map(\.name) == ["drover-ui-51-impl"])
    }

    @Test func theFleetLineShowsEveryMachineAndWrapsOnAPhone() {
        let slots = ["heavy 5/5", "checks Mini 2/3", "checks Nimbus North 1/3", "checks Rack 9 0/1"]
            .map { FfiSlotCount(label: $0, tone: $0 == "heavy 5/5" ? .accent : .muted) }
        let line = spoken(SlotLine(slots: slots))
        #expect(slots.allSatisfy { line.labels.contains($0.label) }, "\(line.labels)")
        #expect(line.height > spoken(SlotLine(slots: Array(slots.prefix(1)))).height)
    }

    @Test func repositoryHostsComeFromTheSharedClient() throws {
        let anvil = try #require(repoHost(provider: "anvil"))
        #expect(anvil.icon == .anvil && anvil.spoken == "Hosted on Anvil")
        let unknown = try #require(repoHost(provider: "new-forge"))
        #expect(unknown.icon == nil && unknown.label == "new-forge")
        #expect(repoHost(provider: "") == nil)
        #expect(spoken(PlaceBadge(unknown, captioned: true)).labels.contains("Hosted on new-forge"))
    }

    @Test func everyPlaceIconHasASymbol() {
        for icon in [FfiIcon.host, .cloud, .anvil, .github, .gitlab] {
            #expect(NSImage(systemSymbolName: icon.symbol, accessibilityDescription: nil) != nil, "\(icon)")
        }
    }
}
