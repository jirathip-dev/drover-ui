// Queue, Lanes and Events rows show normal states as one spoken icon, and their details keep the rest.
import DroverFFI
@testable import DroverUI
import SwiftUI
import Testing

private let icons: [FfiIcon] = [
    .pull, .branch, .queue, .events, .lanes, .ops, .alert, .check, .claude, .codex, .gemini, .provider, .refresh,
    .setup, .settings, .copy, .graph, .repo, .search, .fix, .review, .merge, .inbox, .jobs, .code, .host, .cloud,
    .anvil, .github, .gitlab, .pass, .fail, .tick, .cross, .talk, .pause, .dot, .fleet,
]
private let stages: [FfiIssueStage] = [
    .queued, .spike, .design, .architect, .impl, .checking, .review, .verify, .fix, .readyToMerge, .merged,
    .waitingAsk, .parked, .closed, .unknown,
]
private let long = "A long title that has to be cut on a phone because it does not fit beside the icon and the age"

private func event(_ kind: String, _ json: String = "{}") -> FfiEventRecord {
    FfiEventRecord(
        seq: 4711, ts: FixtureData.now - 120, repo: "drover-ui", issue: 9_999, kind: kind, actor: "mock-actor",
        dataJson: json
    )
}

@MainActor
private func board() -> BoardModel {
    BoardModel(
        service: FixtureBoardService(state: FixtureData.initialState), isDemoMode: true,
        credentials: MemoryCredentials(), preferencesStore: MemoryPreferences()
    )
}

@Suite("State icons")
@MainActor
struct SignalTests {
    @Test func everyIconHasItsOwnSymbol() {
        for icon in icons {
            #expect(NSImage(systemSymbolName: icon.symbol, accessibilityDescription: nil) != nil, "\(icon)")
        }
        #expect(Set(icons.map(\.symbol)).count == icons.count)
        #expect(FfiIcon.fleet.symbol == "square.grid.2x2")
    }

    @Test func everyStageHasASpokenIcon() {
        for stage in stages {
            let signal = stageSignal(stage: stage)
            let end = spoken(StateEnd(model: board(), signal: signal, age: "2m")).labels
            #expect(!signal.label.isEmpty && end.contains(signal.label) && end.contains("2m"), "\(stage) \(end)")
        }
        #expect(stageSignal(stage: .impl).word == nil)
        #expect(stageSignal(stage: .waitingAsk).word == "Needs you")
    }

    @Test(arguments: [DynamicTypeSize.large, .accessibility3])
    func eventRowsKeepTheIconAndAgeBesideALongTitle(size: DynamicTypeSize) {
        let model = board()
        let json = #"{"title":"\#(long)","merge_sha":"abcdef0123","pr":69}"#
        let row = spoken(EventRowCard(event: event("merged", json), model: model) {}, size: size).labels
            .joined(separator: "\n")
        #expect(row.contains("Merged") && row.contains("2m") && row.contains("PR #69"), "\(row)")
        #expect(!row.contains("mock-actor") && !row.contains("abcdef0") && !row.contains("4711"), "\(row)")
        let end = NSHostingView(rootView: StateEnd(model: model, signal: stageSignal(stage: .merged), age: "2m")
            .environment(\.dynamicTypeSize, size))
        #expect(end.fittingSize.width > 0 && end.fittingSize.width < 90)
    }

    @Test func eventDetailKeepsWhatTheRowLeavesOut() {
        let json = #"{"title":"Done","merge_sha":"abcdef0123"}"#
        let detail = spoken(EventDetailSheet(event: event("merged", json), model: board())).labels
            .joined(separator: "\n")
        #expect(detail.contains("mock-actor") && detail.contains("abcdef0"), "\(detail)")
    }

    @Test func unknownEventsFallBackToTheirText() {
        let row = eventRow(event: event("moon-landed"), issueTitle: "Fly there")
        #expect(row.signal.icon == .dot && row.signal.word == "Moon landed" && row.title == "Fly there")
        #expect(eventRow(event: event("checks-fail"), issueTitle: "").signal.tone == .bad)
    }

    @Test(arguments: [DynamicTypeSize.large, .accessibility3])
    func mergedRowsOpenADetailWithTheCommit(size: DynamicTypeSize) throws {
        let model = board()
        let item = FfiRecentDone(
            repo: "drover-ui", issue: 40, title: long, prNumber: 41, mergeSha: "feedbeef99", mergedAt: FixtureData.now - 120
        )
        let row = spoken(MergedRowCard(item: item, model: model), size: size).labels.joined(separator: "\n")
        #expect(row.contains("Merged") && row.contains("PR #41") && !row.contains("feedbee"), "\(row)")
        #expect(item.entry.stage == .merged && item.entry.prNumber == 41)
    }
}
