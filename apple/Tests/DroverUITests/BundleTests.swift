// Bundles and pull requests left out of one, as the Apple queue and issue detail show them.
import DroverFFI
@testable import DroverUI
import SwiftUI
import Testing

private let checking = FfiPhase(icon: .setup, tone: .cyan, rhythm: .steps, cycleMs: 1350)
private let bundle = FfiBundle(
    key: "atlas/b7f3", state: "checking", since: 1_797_846_480, machine: "Nimbus North", size: 3, running: true
)

private func entry(_ issue: UInt64, _ title: String) -> FfiQueueEntry {
    FfiQueueEntry(
        repo: "atlas", issue: issue, position: Int64(issue), stage: .checking, round: 1, blockedBy: [], lane: nil,
        prNumber: issue + 10, prUrl: nil, issueUrl: nil, title: title, headSha: nil, failedHeads: [],
        lastVerdict: nil, waiting: nil, updatedAt: 1_797_847_000, isSpike: false
    )
}

private func row(_ entry: FfiQueueEntry, bundled: Bool, alone: Bool = false) -> FfiQueueRow {
    func status() -> FfiQueueStatus {
        FfiQueueStatus(
            signal: FfiSignal(icon: .setup, tone: .cyan, label: "Checking", word: nil), label: "Checking",
            phase: checking, moving: false, reason: nil, reasonTone: .muted, started: nil, machine: nil
        )
    }
    return FfiQueueRow(
        repo: entry.repo, issue: entry.issue, inProgress: true, rank: nil, repoRank: nil, pending: [], completed: [],
        unknown: [], checksRunning: false, status: status(), checks: nil, waitReason: nil, prWait: false,
        tone: .cyan, steps: [], search: entry.title?.lowercased() ?? "", verdicts: [],
        rowStatus: status(), bundle: bundled ? bundle.key : nil,
        companions: bundled ? ["PR #20 · Second member", "PR #21 · Third member"] : [],
        aloneNote: alone ? "Checks alone: conflicts with staging" : nil,
        aloneReason: alone ? "Checks alone: it does not merge into the integration branch" : nil
    )
}

@MainActor
private func board() -> BoardModel {
    let queue = [
        entry(5, "First member"), entry(9, "Left out"), entry(10, "Second member"), entry(11, "Third member"),
    ]
    let base = FixtureData.initialState.snapshot
    let presentation = FfiPresentation(
        activeRepos: ["atlas"], summary: [0, 0, 0, 0], blocked: 0, lanes: [],
        entries: queue.map { row($0, bundled: $0.issue != 9, alone: $0.issue == 9) },
        graph: [], pulls: [], epics: [], slots: [], bundles: [bundle]
    )
    let state = FfiBoardState(
        revision: 1, connection: .live,
        snapshot: FfiBoardSnapshot(
            fetchedAt: 1_797_847_200, status: base.status, stats: nil, queue: queue, recentDone: [], doneHours: 24,
            lanes: [], asks: [], events: [], issues: [], setup: nil, jobs: nil, presentation: presentation
        ),
        stale: false, refreshNeeded: false, lastError: nil, sseReconnects: 0, lastEventId: nil
    )
    return BoardModel(
        service: FixtureBoardService(state: state), isDemoMode: true, credentials: MemoryCredentials(),
        preferencesStore: MemoryPreferences()
    )
}

@MainActor
private func rows(_ model: BoardModel, _ entries: [FfiQueueEntry], size: DynamicTypeSize = .large) -> String {
    let view = QueueRows(entries: entries, model: model, groupEpics: false, graph: false)
    return spoken(view, size: size).labels.joined(separator: "\n")
}

@Suite("Bundles")
@MainActor
struct BundleTests {
    @Test(arguments: [DynamicTypeSize.large, .accessibility3])
    func membersSitTogetherUnderOneSpokenHeading(size: DynamicTypeSize) throws {
        let model = board()
        let text = rows(model, model.snapshot.queue, size: size)
        #expect(text.contains("Bundle of 3 pull requests, checking on Nimbus North, for"), "\(text)")
        let order = try ["Bundle of 3", "atlas#5", "atlas#10", "atlas#11", "atlas#9"].map {
            try #require(text.range(of: $0), "\($0) in \(text)").lowerBound
        }
        #expect(order == order.sorted(), "\(text)")
        #expect(text.contains("Checks alone: conflicts with staging"))
    }

    @Test func aFilterKeepsTheFullSize() {
        let model = board()
        let text = rows(model, model.snapshot.queue.filter { $0.issue == 10 })
        #expect(text.contains("Bundle of 3 pull requests, 1 shown, checking"), "\(text)")
        let left = rows(model, model.snapshot.queue.filter { $0.issue == 9 })
        #expect(!left.contains("Bundle of"))
    }

    @Test func membersDoNotRepeatTheSharedStatus() throws {
        let model = board()
        let member = try #require(model.snapshot.queue.first { $0.issue == 5 })
        let text = spoken(QueueRowCard(entry: member, model: model)).labels.joined(separator: "\n")
        #expect(text.contains("PR #15"))
        #expect(!text.contains("Nimbus") && !text.contains("Checks alone"), "\(text)")
    }

    @Test func issueDetailListsTheOthersOrTheFullReason() throws {
        let model = board()
        let detail = { (issue: UInt64) throws -> String in
            let entry = try #require(model.snapshot.queue.first { $0.issue == issue })
            return spoken(BundleDetail(model: model, entry: entry)).labels.joined(separator: "\n")
        }
        let member = try detail(5)
        #expect(member.contains("Bundle of 3 pull requests") && !member.contains("shown"))
        #expect(member.contains("PR #20 · Second member") && member.contains("PR #21 · Third member"), "\(member)")
        let left = try detail(9)
        #expect(left == "Checks alone: it does not merge into the integration branch", "\(left)")
    }

    @Test func queueRowsKeepTheirIssueWhenAnotherRowLeaves() {
        func cards(_ active: [UInt64], _ queued: [UInt64]) -> [QueueCard] {
            let sections = [("In progress", active), ("Queued", queued)].filter { !$0.1.isEmpty }
            let lines = sections.flatMap { name, issues in
                [QueueLine.section(name, UInt64(issues.count))]
                    + issues.map { QueueLine.issue(entry($0, "Issue \($0)"), bundled: false) }
            }
            return QueueCard.group(lines, queueRails(keys: lines.map(\.key), edges: [], focus: nil, compact: true))
        }
        func holders(_ cards: [QueueCard]) -> [String: String] {
            Dictionary(uniqueKeysWithValues: cards.flatMap { card in card.rows.map { ($0.line.key, card.id + "/" + $0.id) } }
                .filter { !$0.0.isEmpty })
        }
        let before = cards([1, 2, 3], [4, 5])
        #expect(before.map(\.titled) == [true, false, true, false])
        #expect(before.map(\.rows.count) == [1, 3, 1, 2])
        #expect(Set(before.map(\.id)).count == before.count)
        let first = holders(before)
        #expect(Set(first.values).count == 5)
        for after in [cards([2, 3], [4, 5]), cards([1, 2, 3], [5]), cards([], [4, 5]), cards([6, 1, 2, 3], [4, 5])] {
            for (issue, id) in holders(after) where first[issue] != nil {
                #expect(first[issue] == id, "\(issue) must keep its identity")
            }
        }
    }
}
