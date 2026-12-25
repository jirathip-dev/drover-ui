// Vibration limits on a controlled clock, and which board changes are felt at all.
import DroverFFI
@testable import DroverUI
import Foundation
import SwiftUI
import Testing

@MainActor
private struct HapticBench {
    let clock = ToastClock()
    let haptics: Haptics

    init() {
        let clock = clock
        haptics = Haptics(now: { clock.time }, sleep: { try await clock.sleep($0) })
    }

    var played: [HapticEvent] { log.events }
    private let log = Log()

    @MainActor private final class Log {
        var events: [HapticEvent] = []
        var count = 0
    }

    /// Notes a vibration that happened since the last look.
    func look() {
        guard let pulse = haptics.pulse, pulse.count != log.count else { return }
        #expect(pulse.count == log.count + 1, "two vibrations at once")
        log.count = pulse.count
        log.events.append(pulse.event)
    }

    func play(_ event: HapticEvent) async {
        let before = clock.startedCount
        haptics.play(event)
        look()
        for _ in 0..<50 where clock.startedCount == before { await Task.yield() }
    }

    func advance(_ millis: Int) async {
        clock.advance(.milliseconds(millis))
        for _ in 0..<50 { await Task.yield() }
        look()
    }
}

@Suite("Vibrations")
@MainActor
struct HapticsTests {
    @Test func eachEventHasItsFeedback() {
        #expect(HapticEvent.tabChanged.feedback == .selection && HapticEvent.optionChosen.feedback == .selection)
        #expect(HapticEvent.answered.feedback == .success && HapticEvent.failed("refused").feedback == .error)
        #expect(HapticEvent.needsYou.feedback == .warning)
    }

    @Test func lightTicksAreAtLeast600MillisecondsApart() async {
        let bench = HapticBench()
        await bench.play(.tabChanged)
        await bench.advance(599)
        await bench.play(.tabChanged)
        #expect(bench.played == [.tabChanged])
        await bench.advance(1)
        #expect(bench.played == [.tabChanged])
        await bench.play(.optionChosen)
        #expect(bench.played == [.tabChanged, .optionChosen])
    }

    @Test func aFastAnswerIsFeltOnceTheTickIsOver() async {
        let bench = HapticBench()
        await bench.play(.optionChosen)
        await bench.advance(100)
        await bench.play(.answered)
        await bench.advance(499)
        #expect(bench.played == [.optionChosen])
        await bench.advance(1)
        #expect(bench.played == [.optionChosen, .answered])
        await bench.play(.tabChanged)
        #expect(bench.played.count == 2)
    }

    @Test func anErrorTakesThePlaceOfAWaitingVibration() async {
        let bench = HapticBench()
        await bench.play(.tabChanged)
        await bench.play(.needsYou)
        await bench.play(.failed("refused"))
        await bench.play(.answered)
        await bench.advance(600)
        #expect(bench.played == [.tabChanged, .failed("refused")])
    }

    @Test func theSameErrorStaysSilentFor10SecondsAfterItWasFelt() async {
        let bench = HapticBench()
        await bench.play(.failed("refused"))
        await bench.advance(5_000)
        await bench.play(.failed("refused"))
        await bench.play(.failed("offline"))
        #expect(bench.played == [.failed("refused"), .failed("offline")])
        await bench.advance(4_999)
        await bench.play(.failed("refused"))
        #expect(bench.played.count == 2)
        await bench.advance(1)
        await bench.play(.failed("refused"))
        #expect(bench.played == [.failed("refused"), .failed("offline"), .failed("refused")])
    }

    @Test func onlyPickingAnotherTabTicks() {
        let haptics = Haptics()
        var selected = BoardTab.queue
        let source = Binding { selected } set: { selected = $0 }
        let tab = haptics.binding(source, plays: .tabChanged)
        tab.wrappedValue = .queue
        source.wrappedValue = .events
        #expect(haptics.pulse == nil)
        tab.wrappedValue = .lanes
        #expect(selected == .lanes && haptics.pulse?.event == .tabChanged)
    }

    @Test func anAcceptedAnswerIsASuccessAndARefusedOneAnError() async throws {
        let service = ControlledBoardService()
        let model = BoardModel(service: service, credentials: MemoryCredentials(), preferencesStore: MemoryPreferences())
        let ask = try #require(model.openAsks.first)
        service.setAnswerError(.Http(status: 500, message: "refused"))
        await model.answerAsk(ask, choice: "1")
        #expect(model.haptics.pulse == .init(count: 1, event: .failed("refused")))

        let accepting = BoardModel(service: FixtureBoardService(), credentials: MemoryCredentials(), preferencesStore: MemoryPreferences())
        await accepting.answerAsk(ask, choice: "1")
        #expect(accepting.haptics.pulse == .init(count: 1, event: .answered))
    }

    @Test func otherBoardUpdatesAndLostConnectionsAreSilent() async throws {
        let (model, service) = board([ask("a")])
        await model.start()
        service.setRefreshHandler { _, _ in makeBoardState(asks: [], events: FixtureData.sampleEvents) }
        await model.refresh()
        service.failNextRefreshes([.Network(message: "refused", offline: true)])
        await model.refresh()
        #expect(model.toast?.tone == .bad)
        try #require(service.latestListener).onEnd(error: .Local(message: "connection reset"))
        for _ in 0..<200 where model.boardState.connection == .live { await Task.yield() }
        model.jumpToLane(named: "drover-ui-51-impl")
        #expect(model.haptics.pulse == nil)
        model.stop()
    }

    @Test func aNewQuestionIsFeltOnceAndOnlyWhileTheAppIsOpen() async {
        let (model, service) = board([ask("a")])
        func serve(_ ids: String...) {
            let asks = ids.map { ask($0) }
            service.setRefreshHandler { _, _ in makeBoardState(asks: asks, events: []) }
        }
        await model.start()
        #expect(model.haptics.pulse == nil)
        serve("a", "b")
        await model.refresh()
        await model.refresh()
        #expect(model.haptics.pulse == .init(count: 1, event: .needsYou))

        model.leaveScreen()
        serve("a", "b", "c")
        await model.refresh()
        serve("a", "b", "c", "d")
        await model.start()
        #expect(model.haptics.pulse?.count == 1)
        model.stop()
    }

    @Test func aQuestionInAPausedRepositoryStaysQuiet() async throws {
        let (model, service) = board([])
        await model.start()
        let repo = try #require(model.repos.first { $0.paused }).name
        service.setRefreshHandler { _, _ in makeBoardState(asks: [ask("quiet", repo: repo)], events: []) }
        await model.refresh()
        #expect(model.openAsks.count == 1 && model.haptics.pulse == nil)
        model.stop()
    }

    private func board(_ asks: [FfiAskRecord]) -> (BoardModel, ControlledBoardService) {
        let service = ControlledBoardService(state: makeBoardState(asks: asks, events: []))
        service.setRefreshHandler { _, _ in makeBoardState(asks: asks, events: []) }
        let model = BoardModel(service: service, credentials: MemoryCredentials(), preferencesStore: MemoryPreferences())
        return (model, service)
    }
}

private func ask(_ id: String, repo: String = "drover-ui") -> FfiAskRecord {
    FfiAskRecord(
        id: id, repo: repo, issue: nil, kind: "question", question: "Ship it?", options: [], status: "open",
        answer: nil, answeredBy: nil, createdAt: 0, answeredAt: nil, images: []
    )
}
