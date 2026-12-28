// Pull requests whose check runs, below the working lanes.
import DroverFFI
@testable import DroverUI
import SwiftUI
import Testing

private let nimbus = FfiBadge(
    caption: "Runs on", label: "Nimbus North", icon: .cloud, spoken: "Runs on Nimbus North, cloud machine"
)
private let titles = [
    "Nightly backup reads the new store", "Sign in with the managed identity", "Start a retried run by hand",
    "An open tab keeps the old account after it changes in another tab", "Field and daily report polish",
]

@MainActor
private func board(tests: Int, agent: Bool, machine: FfiBadge? = nil) -> BoardModel {
    var state = FixtureData.initialState
    let base = state.snapshot
    let now = FixtureData.now
    let entries = titles.prefix(tests).enumerated().map { index, title in
        FfiQueueEntry(
            repo: "atlas", issue: UInt64(201 + index), position: Int64(index), stage: .checking, round: 0, blockedBy: [],
            lane: nil, prNumber: UInt64(301 + index), prUrl: nil, issueUrl: nil, title: title, headSha: nil,
            failedHeads: [], lastVerdict: nil, waiting: "checks running", updatedAt: now - 60, isSpike: false
        )
    }
    let rows = entries.enumerated().map { index, entry in
        FfiTestRow(
            repo: entry.repo, issue: entry.issue, reference: "atlas#\(entry.issue)", title: entry.title ?? "",
            pr: entry.prNumber, since: now - 660 - Int64(index) * 420, machine: machine,
            signal: FfiSignal(icon: .setup, tone: .cyan, label: "Checking, running", word: nil),
            phase: FfiPhase(icon: .setup, tone: .cyan, rhythm: .steps, cycleMs: 1350),
            pet: FfiRowPet(picture: FfiPicture(id: "sheepdog", sheet: nil), agent: "Drover", act: .reviewing, moving: true, mark: .checking),
            search: "atlas#\(entry.issue) \(entry.title?.lowercased() ?? "")"
        )
    }
    state.connection = .live
    state.stale = false
    state.snapshot.queue = entries
    state.snapshot.asks = []
    state.snapshot.lanes = agent ? Array(base.lanes.prefix(1)) : []
    state.snapshot.presentation = FfiPresentation(
        activeRepos: [], summary: [0, 0, 0, 0], blocked: 0, lanes: [], entries: [], graph: [], pulls: [], epics: [],
        slots: [], tests: rows, lanesCount: UInt64(tests + (agent ? 1 : 0))
    )
    return BoardModel(
        service: FixtureBoardService(state: state), isDemoMode: true, credentials: MemoryCredentials(),
        preferencesStore: MemoryPreferences()
    )
}

@Suite("Running checks on Lanes")
@MainActor
struct LanesTestingTests {
    @Test func checksWithoutAnAgentAreNotAnEmptyPage() {
        let page = spoken(LanesView(model: board(tests: 5, agent: false)).frame(height: 900)).labels
        #expect(page.contains("Testing · 5"), "\(page)")
        #expect(!page.contains { $0.contains("No matching lanes") })
        #expect(!page.contains { $0.hasPrefix("Working") })
    }

    @Test func withoutARunningCheckTheSectionIsAbsent() {
        let agent = spoken(LanesView(model: board(tests: 0, agent: true)).frame(height: 900)).labels
        #expect(agent.contains("Working · 1"), "\(agent)")
        #expect(!agent.contains { $0.hasPrefix("Testing") })
        let idle = spoken(LanesView(model: board(tests: 0, agent: false)).frame(height: 900)).labels
        #expect(idle.contains { $0.contains("No matching lanes") }, "\(idle)")
    }

    @Test func theTabCountsAgentsAndTests() {
        #expect(board(tests: 5, agent: true).lanesTabCount == 6)
        #expect(board(tests: 5, agent: false).lanesTabCount == 5)
        let model = board(tests: 5, agent: true)
        #expect(model.liveLaneCount == 1)
    }

    @Test(arguments: [DynamicTypeSize.large, .accessibility3])
    func aRowNamesTheMachineOnlyWhenTheServerDoes(size: DynamicTypeSize) throws {
        for machine in [nimbus, nil] {
            let model = board(tests: 1, agent: false, machine: machine)
            let test = try #require(model.filteredTests.first)
            let text = spoken(TestRowCard(test: test, model: model), size: size).labels.joined(separator: "\n")
            for part in ["atlas#201", titles[0], "PR #301", "Checking, running"] { #expect(text.contains(part), "\(text)") }
            #expect(text.contains(nimbus.spoken) == (machine != nil), "\(text)")
        }
    }

    @Test func aTestOpensItsQueueEntryAndTheFilterFindsIt() throws {
        let model = board(tests: 5, agent: true)
        model.searchText = "Managed"
        #expect(model.filteredTests.map(\.issue) == [202])
        let test = try #require(model.filteredTests.first)
        #expect(model.queueEntry(for: test)?.id == "atlas#202")
        #expect(model.lanePictures.contains(FfiPicture(id: "sheepdog", sheet: nil)))
    }
}
