// Events the app holds: the live window, the older rows kept below it, and how far each filter has read the log.
import DroverFFI

/// The list on show fills the cache of older rows without a hole first. Only a load that starts on a full cache goes on
/// below it, and then the newest older rows make room and `gap` says where they are missing.
struct EventHistory {
    typealias Filter = BoardModel.EventsFilterKey

    private struct Paged {
        let event: FfiEventRecord
        let order: UInt64
    }

    let maxPaged: Int
    private let maxLive: Int
    private var live: [Int64: FfiEventRecord] = [:]
    private var paged: [Int64: Paged] = [:]
    private var order: UInt64 = 0
    private(set) var liveOldest: Int64?
    private var liveNewest: Int64?
    private var unfilteredOldest: Int64?
    private var cursors: [Filter: Int64] = [:]
    private var active = Filter(view: FfiRepoView(filter: .active, repos: [], lanes: []), group: nil, search: "")
    private var loading = false
    private var startedFull = false
    private var pastFull = false
    /// The newest event that is missing between the rows above it and the older rows below it in the list on show.
    private(set) var gap: Int64?
    /// Changes when the server's history was replaced.
    private(set) var epoch: UInt64 = 0

    init(maxLive: Int, maxPaged: Int) {
        self.maxLive = maxLive
        self.maxPaged = maxPaged
    }

    var pagedCount: Int { paged.count }

    var all: [FfiEventRecord] {
        var bySeq = paged.mapValues(\.event)
        for (seq, event) in live { bySeq[seq] = event }
        return bySeq.values.sorted { $0.seq > $1.seq }
    }

    /// Rows another filter loaded from further back stay out until this one reaches them.
    func rows(for filter: Filter) -> [FfiEventRecord] {
        let floor = floor(for: filter) ?? .min
        return all.filter { $0.seq >= floor && filter.matches($0) }
    }

    /// The oldest event `filter` has read down to, where its next load starts.
    func floor(for filter: Filter) -> Int64? {
        [liveOldest, cursors[filter], unfilteredOldest].compactMap { $0 }.min()
    }

    /// Puts `filter` on show. Returns `false` if it was already.
    mutating func show(_ filter: Filter) -> Bool {
        guard filter != active else { return false }
        if gap != nil { cursors.removeValue(forKey: active) }
        active = filter
        gap = nil
        pastFull = false
        cursors = cursors.filter { $0.key.search.isEmpty || $0.key == filter }
        return true
    }

    /// Lets go of every older row, so that the next load starts right below the live window.
    mutating func startOver() {
        paged = [:]
        cursors = [:]
        unfilteredOldest = nil
        gap = nil
        pastFull = false
        startedFull = false
    }

    mutating func reset() {
        startOver()
        epoch &+= 1
        live = [:]
        liveOldest = nil
        liveNewest = nil
    }

    /// Takes the live window of a new board. Returns `true` if the list on show no longer reaches as far back.
    mutating func take(_ events: [FfiEventRecord]) -> Bool {
        let seqs = events.map(\.seq)
        guard let nextMin = seqs.min(), let nextMax = seqs.max() else {
            if !live.isEmpty || !paged.isEmpty || liveOldest != nil { reset() }
            return false
        }
        // A window that jumped past the known range would leave a hole that no load fills, and one that ends below it
        // comes from a server that started over. Both drop the old history.
        if let newest = liveNewest, (newest < Int64.max && nextMin > newest + 1) || nextMax < newest { reset() }
        liveOldest = min(liveOldest ?? nextMin, nextMin)
        liveNewest = max(liveNewest ?? nextMax, nextMax)
        for event in events { live[event.seq] = event }
        return trimLive()
    }

    private mutating func trimLive() -> Bool {
        guard live.count > maxLive, let oldest = liveOldest,
            let newOldest = live.keys.sorted(by: >).prefix(maxLive).last
        else { return false }
        let reached = floor(for: active)
        var dropped = live.values.filter { $0.seq < newOldest && paged[$0.seq] == nil }
        live = live.filter { $0.key >= newOldest }
        liveOldest = max(oldest, newOldest)
        let listed = dropped.filter(active.matches)
        let keeps = eventsKeepTrimmed(loading: loading, loaded: reached != oldest)
        if keeps {
            cursors[active] = reached
            if let gap {
                self.gap = listed.map(\.seq).reduce(gap, max)
            } else {
                dropped.removeAll(where: active.matches)
                cache(listed)
            }
        }
        if dropped.isEmpty {
            unfilteredOldest = min(unfilteredOldest ?? oldest, oldest)
        } else {
            forget(dropped)
            if !keeps, !listed.isEmpty { cursors.removeValue(forKey: active) }
        }
        // Rows of the list stay until the load that is out ends, because its page joins the oldest of them.
        let stepped = !loading && makeRoom()
        return stepped || (!keeps && !listed.isEmpty)
    }

    /// Starts a load for the list on show and returns where it reads from.
    mutating func beginLoad() -> Int64? {
        loading = true
        startedFull = paged.count >= maxPaged && splitPaged().others.isEmpty
        return floor(for: active)
    }

    /// Keeps a page of the load that is out. Returns `false` if the list filled up and the load has to end.
    mutating func keep(_ events: [FfiEventRecord], readTo cursor: Int64?) -> Bool {
        if let cursor {
            if startedFull, cursor < floor(for: active) ?? .min { pastFull = true }
            cursors[active] = min(cursors[active] ?? cursor, cursor)
            if active.isEverything, gap == nil { unfilteredOldest = min(unfilteredOldest ?? cursor, cursor) }
        }
        cache(events)
        return !makeRoom()
    }

    mutating func endLoad() {
        guard loading else { return }
        loading = false
        startedFull = false
        _ = makeRoom()
    }

    private mutating func cache(_ events: [FfiEventRecord]) {
        for event in events {
            order &+= 1
            paged[event.seq] = Paged(event: event, order: order)
        }
    }

    /// The older rows of the list on show, and those that only other lists have.
    private func splitPaged() -> (listed: [Paged], others: [Paged]) {
        let floor = floor(for: active) ?? .min
        let top = liveOldest ?? .min
        var listed: [Paged] = []
        var others: [Paged] = []
        for row in paged.values {
            let seq = row.event.seq
            if seq < top, seq >= floor, active.matches(row.event) { listed.append(row) } else { others.append(row) }
        }
        return (listed, others)
    }

    /// Drops what does not fit: rows of other lists first, then the oldest rows of this one, or its newest once it went
    /// on past a full cache. Returns `true` if the list no longer reaches as far back.
    private mutating func makeRoom() -> Bool {
        let excess = paged.count - maxPaged
        guard excess > 0 else { return false }
        if let reached = floor(for: active), reached < liveOldest ?? .min { cursors[active] = reached }
        var (listed, others) = splitPaged()
        drop(others.sorted { $0.order < $1.order }.prefix(excess).map(\.event))
        let overflow = excess - others.count
        guard overflow > 0 else { return false }
        listed.sort { $0.event.seq > $1.event.seq }
        if pastFull {
            gap = max(gap ?? .min, listed[0].event.seq)
            drop(listed.prefix(overflow).map(\.event))
            return false
        }
        drop(listed.suffix(overflow).map(\.event))
        cursors[active] = listed[listed.count - overflow - 1].event.seq
        return true
    }

    private mutating func drop(_ events: [FfiEventRecord]) {
        for event in events { paged.removeValue(forKey: event.seq) }
        forget(events)
    }

    /// Takes back how far the other filters read if one of `events` was theirs.
    private mutating func forget(_ events: [FfiEventRecord]) {
        unfilteredOldest = nil
        for key in Array(cursors.keys) where key != active && events.contains(where: key.matches) {
            cursors.removeValue(forKey: key)
        }
    }
}
