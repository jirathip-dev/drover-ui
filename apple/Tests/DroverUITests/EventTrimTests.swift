// Live updates that push events out of the full live window while the reader pages back.
import DroverFFI
import Foundation
import Testing

@testable import DroverUI

/// A log that grows by one event before it answers each page, as on a busy server.
@MainActor private final class BusyLog {
    enum Trim: CaseIterable { case duringLoads, betweenLoads }

    static let live: Int64 = 100
    let model: BoardModel
    let trim: Trim
    let maxPaged: Int
    var fails = false
    private(set) var newest: Int64 = 600

    init(trim: Trim, maxPaged: Int = 5_000) async {
        self.trim = trim
        self.maxPaged = maxPaged
        let service = ControlledBoardService(url: "https://busy.example", state: makeStateWithEvents([]))
        model = BoardModel(
            service: service, isDemoMode: false, credentials: MemoryCredentials(),
            preferencesStore: MemoryPreferences(), maxRetainedEvents: Int(Self.live), maxPagedEvents: maxPaged
        )
        model.repoFilter = .all
        await model.start()
        grow(by: 0)
        service.setEventsHandler { [weak self] repo, limit, before, kinds in
            try await self?.page(repo: repo, limit: limit, before: before, kinds: kinds) ?? []
        }
    }

    func event(_ seq: Int64) -> FfiEventRecord {
        makeEvent(seq: seq, repo: seq % 2 == 0 ? "atlas" : "beta", kind: seq % 3 == 0 ? "merged" : "update-failed")
    }

    func grow(by count: Int64) {
        newest += count
        model.applyBoardState(makeStateWithEvents(((newest - Self.live + 1)...newest).reversed().map(event)))
    }

    private func page(repo: String?, limit: UInt32?, before: Int64?, kinds: [String]) throws -> [FfiEventRecord] {
        if trim == .duringLoads { grow(by: 1) }
        if fails { throw FfiError.Http(status: 500, message: "synthetic failure") }
        let older = (1..<(before ?? newest + 1)).reversed().lazy.map(event)
        let wanted = older.filter { (repo == nil || $0.repo == repo) && (kinds.isEmpty || kinds.contains($0.kind)) }
        return Array(wanted.prefix(Int(limit ?? 50)))
    }

    func load() async {
        if trim == .betweenLoads { grow(by: 1) }
        await model.loadOlderEvents()
    }

    /// The newest events of the log that match the filter on show.
    func expected(_ count: Int) -> [Int64] {
        let filter = model.eventsFilter
        return Array((1...newest).reversed().lazy.map(self.event).filter(filter.matches).map(\.seq).prefix(count))
    }

    var shown: [Int64] { model.filteredEvents.map(\.seq) }

    /// Whether the list is the newest events of the log without a hole, except for the gap that the app reports.
    var isHonest: Bool {
        let shown = shown
        guard let gap = model.eventsGap else { return shown == expected(shown.count) }
        let log = expected(.max)
        guard let last = shown.last, let resumes = shown.first(where: { $0 < gap }) else { return false }
        return shown == log.filter { $0 > gap || ($0 <= resumes && $0 >= last) }
    }
}

@Test(arguments: BusyLog.Trim.allCases, [nil, "merges", "queue"])
@MainActor private func bug_189_ios_events_reach_the_first_event_while_every_load_sees_a_live_trim(
    trim: BusyLog.Trim, group: String?
) async {
    let log = await BusyLog(trim: trim)
    defer { log.model.stop() }
    log.model.selectedEventKind = group
    for _ in 0..<40 where log.model.eventsEnd != .history {
        let before = log.shown.count
        await log.load()
        #expect(log.shown == log.expected(log.shown.count))
        #expect(log.shown.count > before || log.model.eventsEnd == .history, "a load that succeeded added nothing")
    }
    #expect(log.model.eventsEnd == .history)
    #expect(log.shown == log.expected(.max))
}

@Test @MainActor func bug_189_ios_events_stay_whole_when_a_load_with_a_live_trim_fails() async {
    let log = await BusyLog(trim: .duringLoads)
    defer { log.model.stop() }
    await log.load()
    let oldest = log.shown.last
    log.fails = true
    await log.load()
    #expect(log.model.eventsEnd == .failed)
    #expect(log.shown.last == oldest)
    #expect(log.shown == log.expected(log.shown.count))
    log.fails = false
    await log.load()
    #expect(log.shown == log.expected(log.shown.count))
    #expect(log.shown.count == 201 + 2)
}

/// 51 has room for one page and one trimmed event, 100 for two pages.
@Test(arguments: BusyLog.Trim.allCases, [51, 100])
@MainActor private func bug_189_ios_events_go_on_past_a_full_cache_while_live_updates_trim(
    trim: BusyLog.Trim, maxPaged: Int
) async {
    let log = await BusyLog(trim: trim, maxPaged: maxPaged)
    defer { log.model.stop() }
    var oldest = Int64.max
    for _ in 0..<20 where log.model.eventsEnd != .history {
        await log.load()
        #expect(log.isHonest)
        #expect(log.model.allEvents.count <= 100 + maxPaged)
        #expect(log.shown.last ?? .max < oldest || log.model.eventsEnd == .history, "a load went back up the log")
        oldest = log.shown.last ?? .max
    }
    #expect(log.model.eventsEnd == .history)
    #expect(log.shown.last == 1)
    #expect(log.model.eventsGap != nil)

    log.grow(by: 3)
    #expect(log.isHonest)
    #expect(log.shown.last == 1, "a live update moved a list that reached the first event")

    log.model.restartEvents()
    #expect(log.model.eventsGap == nil)
    #expect(log.shown == log.expected(100))
    await log.load()
    #expect(log.shown == log.expected(log.shown.count))
    #expect(log.shown.count >= 150)
}

@Test(arguments: BusyLog.Trim.allCases, [51, 100])
@MainActor private func bug_189_ios_events_have_no_hole_until_a_load_starts_on_a_full_cache(
    trim: BusyLog.Trim, maxPaged: Int
) async {
    let log = await BusyLog(trim: trim, maxPaged: maxPaged)
    defer { log.model.stop() }
    for _ in 0..<(maxPaged / 50) {
        await log.load()
        #expect(log.shown == log.expected(log.shown.count))
    }
    log.fails = true
    for _ in 0..<3 {
        await log.load()
        log.grow(by: 7)
        #expect(log.model.eventsGap == nil)
        #expect(log.shown == log.expected(100 + maxPaged))
    }
    log.fails = false
    let oldest = log.shown.last ?? 0
    await log.load()
    #expect(log.isHonest)
    #expect(log.shown.last ?? .max <= oldest - 49)
}

@Test @MainActor func bug_189_ios_events_give_up_rows_of_other_filters_before_their_own() async {
    let log = await BusyLog(trim: .betweenLoads, maxPaged: 100)
    defer { log.model.stop() }
    log.model.selectedEventKind = "merges"
    await log.load()
    #expect(log.shown == log.expected(log.shown.count))
    log.model.selectedEventKind = nil
    await log.load()
    await log.load()
    #expect(log.model.eventsGap == nil)
    #expect(log.shown == log.expected(200))
    log.model.selectedEventKind = "merges"
    #expect(log.shown == log.expected(log.shown.count))
    await log.load()
    #expect(log.shown == log.expected(log.shown.count))
}

@Test(arguments: 1...24 as ClosedRange<UInt64>)
@MainActor func bug_189_ios_events_say_where_they_are_missing_on_any_trace(seed: UInt64) async {
    var state = seed &* 0x9E37_79B9_7F4A_7C15
    func roll(_ sides: UInt64) -> UInt64 {
        state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
        return (state >> 33) % sides
    }
    let log = await BusyLog(trim: roll(2) == 0 ? .duringLoads : .betweenLoads, maxPaged: [20, 51, 100, 130][Int(roll(4))])
    defer { log.model.stop() }
    var trace: [String] = []
    for _ in 0..<60 {
        switch roll(10) {
        case 0: log.model.selectedEventKind = [nil, "merges", "queue"][Int(roll(3))]
        case 1: log.model.repoFilter = [.all, .one("atlas"), .one("beta")][Int(roll(3))]
        case 2, 3: log.grow(by: Int64(roll(40)))
        case 4: log.model.restartEvents()
        default:
            log.fails = roll(4) == 0
            await log.load()
        }
        trace.append("\(log.model.eventsFilter) \(log.newest) \(log.shown.last ?? 0) \(log.model.eventsGap ?? 0)")
        let ended = log.model.eventsEnd != .history || log.shown.last == log.expected(.max).last
        guard log.isHonest, ended, log.model.allEvents.count <= 100 + log.maxPaged else {
            Issue.record("seed \(seed): \(trace.suffix(4))")
            return
        }
    }
}
