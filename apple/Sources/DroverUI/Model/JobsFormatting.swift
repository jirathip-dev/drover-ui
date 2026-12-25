// Pure schedule/ratchet formatting, live-lane status reconciliation, and metric trend helpers matching the Web [jobs] tab.
import DroverFFI
import Foundation

/// Last/next/due timing summary for one scheduled or ratchet job.
public struct JobTiming: Equatable, Sendable {
    public let lastText: String
    public let nextText: String
    public let isDue: Bool

    public init(lastText: String, nextText: String, isDue: Bool) {
        self.lastText = lastText
        self.nextText = nextText
        self.isDue = isDue
    }
}

/// Reconciled execution status for a scheduled job against live lanes and optimistic runs.
public struct EffectiveJobStatus: Equatable, Sendable {
    public let status: String
    public let activeLane: String?
    public let isRunning: Bool

    public init(status: String, activeLane: String?, isRunning: Bool) {
        self.status = status
        self.activeLane = activeLane
        self.isRunning = isRunning
    }

    public var tone: Tone {
        switch status {
        case "running": .accent
        case "ok": .good
        case "error": .bad
        case "skipped": .neutral
        default: .neutral
        }
    }
}

/// Trend summary for a held ratchet metric (`status-ms 14ms ↓`, `bundle-kb 58KB slipped ↑`).
public struct JobMetricTrend: Equatable, Sendable {
    public let name: String
    public let valueText: String
    public let prevText: String?
    public let arrow: String
    public let slipped: Bool
    public let tone: Tone
    public let label: String
}

/// Repo-grouped scheduled jobs with live running and due counters.
public struct JobRepoGroup: Identifiable, Equatable, Sendable {
    public let repo: String
    public let paused: Bool
    public let jobs: [FfiJobRecord]
    public let runningCount: Int
    public let dueCount: Int

    public var id: String { repo }
}

/// Pure formatting and status reconciliation helpers for scheduled/ratchet jobs.
public enum JobFormatting {
    private static let liveLaneStates: Set<String> = [
        "working", "running", "starting", "waiting", "approval", "question", "owner", "checking", "reviewing",
    ]
    private static let dormantLaneStates: Set<String> = ["idle", "asleep"]
    private static let tightUnits: Set<String> = [
        "%", "ms", "s", "us", "ns", "b", "kb", "mb", "gb", "kib", "mib",
    ]

    /// Compact schedule cadence label (`24h`, `7d`, `12h`, `30m`, `1h30m`, `1d12h`, `1m30s`).
    public static func cadence(_ intervalSecs: UInt64?) -> String {
        guard let sec = intervalSecs, sec > 0 else { return "" }
        if sec < 60 { return "\(sec)s" }
        if sec < 3_600 {
            let m = sec / 60
            let remS = sec % 60
            return remS > 0 ? "\(m)m\(remS)s" : "\(m)m"
        }
        if sec <= 86_400 {
            let h = sec / 3_600
            let remM = (sec % 3_600) / 60
            return remM > 0 ? "\(h)h\(remM)m" : "\(h)h"
        }
        let d = sec / 86_400
        let remH = (sec % 86_400) / 3_600
        return remH > 0 ? "\(d)d\(remH)h" : "\(d)d"
    }

    /// Compact duration for last/next run (`45s`, `12m`, `4h`, `3d`).
    public static func compactDuration(_ secs: Int64) -> String {
        let d = max(0, secs)
        if d < 60 { return "\(d)s" }
        if d < 3_600 { return "\(d / 60)m" }
        if d < 86_400 { return "\(d / 3_600)h" }
        return "\(d / 86_400)d"
    }

    /// Computes `{ lastText, nextText, isDue }` for a scheduled/ratchet job row.
    public static func timing(for job: FfiJobRecord, now nowSecs: Int64, isRunning: Bool? = nil) -> JobTiming {
        let hasLast = (job.lastRunAt ?? 0) > 0
        let lastText =
            if let last = job.lastRunAt, last > 0 {
                "last \(compactDuration(max(0, nowSecs - last)))"
            } else {
                "never run"
            }
        let running =
            isRunning
            ?? (job.status.lowercased() == "running" || !(job.activeLane ?? "").isEmpty)
        if running {
            return JobTiming(lastText: lastText, nextText: "running now", isDue: false)
        }
        if !job.enabled {
            return JobTiming(lastText: lastText, nextText: "disabled", isDue: false)
        }
        if job.repoPaused {
            return JobTiming(lastText: lastText, nextText: "paused", isDue: false)
        }
        if job.due == true {
            return JobTiming(lastText: lastText, nextText: "due now", isDue: true)
        }
        if let next = job.nextRunAt, next > 0 {
            let rem = next - nowSecs
            return rem <= 0
                ? JobTiming(lastText: lastText, nextText: "due now", isDue: true)
                : JobTiming(lastText: lastText, nextText: "next \(compactDuration(rem))", isDue: false)
        }
        if let interval = job.intervalSecs, interval > 0 {
            if hasLast, let last = job.lastRunAt {
                let rem = last + Int64(min(interval, UInt64(Int64.max))) - nowSecs
                return rem <= 0
                    ? JobTiming(lastText: lastText, nextText: "due now", isDue: true)
                    : JobTiming(lastText: lastText, nextText: "next \(compactDuration(rem))", isDue: false)
            }
            return job.due == false
                ? JobTiming(lastText: lastText, nextText: "scheduled", isDue: false)
                : JobTiming(lastText: lastText, nextText: "due now", isDue: true)
        }
        return JobTiming(lastText: lastText, nextText: "manual", isDue: false)
    }

    /// Returns whether a lane represents an actively executing one-shot job lane.
    public static func isJobLaneLive(_ lane: FfiLaneInfo) -> Bool {
        if lane.exit != nil { return false }
        let st = lane.state.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return liveLaneStates.contains(st) && !dormantLaneStates.contains(st)
    }

    /// Reconciles a job's live status against active/dead lanes and optimistic in-flight runs.
    public static func effectiveStatus(
        for job: FfiJobRecord,
        lanes: [FfiLaneInfo]?,
        runningKeys: Set<String> = []
    ) -> EffectiveJobStatus {
        let key = "\(job.repo)/\(job.job)"
        let jobLaneName = (job.activeLane ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        let expectedLane = "drv-\(job.repo)-job-\(job.job)"
        let hasLanes = lanes != nil
        let matching = (lanes ?? []).filter { lane in
            !lane.name.isEmpty && (lane.name == jobLaneName || lane.name == expectedLane)
        }
        let liveLane = pickLane(matching.filter(isJobLaneLive), preferredName: jobLaneName)
        let deadLane = liveLane == nil ? pickLane(matching, preferredName: jobLaneName) : nil
        let namedDeadLane = deadLane != nil && !jobLaneName.isEmpty && deadLane?.name == jobLaneName
        let optimistic = runningKeys.contains(key)
        let activeLane: String? =
            if let liveLane {
                liveLane.name
            } else if !hasLanes && !jobLaneName.isEmpty {
                jobLaneName
            } else {
                nil
            }
        let raw = job.status.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let isRunning = optimistic || liveLane != nil || (!hasLanes && (raw == "running" || !jobLaneName.isEmpty))
        let saved = savedStatus(raw)

        let status: String
        if isRunning {
            status = "running"
        } else if namedDeadLane, let deadLane {
            status = deadLaneStatus(deadLane) ?? saved ?? "ok"
        } else if let saved {
            status = saved
        } else if let deadLane {
            status = deadLaneStatus(deadLane) ?? "ok"
        } else if hasLanes && raw == "running" {
            status = "error"
        } else {
            status = "never"
        }
        return EffectiveJobStatus(status: status, activeLane: activeLane, isRunning: isRunning)
    }

    /// Concise badge tag (`ratchet`, `built-in`, or custom kind) beside the job name.
    public static func toneTag(for job: FfiJobRecord) -> (text: String, tone: Tone)? {
        let kind = job.kind.trimmingCharacters(in: .whitespacesAndNewlines)
        if job.ratchet || kind == "ratchet" { return ("ratchet", .accent) }
        if job.builtin || kind == "builtin" { return ("built-in", .neutral) }
        if !kind.isEmpty && kind != "agent" && kind != "scheduled" { return (kind, .neutral) }
        return nil
    }

    /// Formats a ratchet metric value and unit (`14ms`, `1.5s`, `92%`, `420 lines`).
    public static func metricValue(_ value: Double, unit: String = "") -> String {
        let numStr: String
        if value.isFinite {
            let rounded = value.rounded()
            if abs(value - rounded) < 1e-9 && abs(rounded) < Double(Int64.max / 2) {
                numStr = "\(Int64(rounded))"
            } else {
                let twoDecimals = (value * 100).rounded() / 100
                if twoDecimals.truncatingRemainder(dividingBy: 1) == 0 {
                    numStr = "\(Int64(twoDecimals))"
                } else {
                    var formatted = String(format: "%.2f", twoDecimals)
                    while formatted.hasSuffix("0") { formatted.removeLast() }
                    if formatted.hasSuffix(".") { formatted.removeLast() }
                    numStr = formatted
                }
            }
        } else {
            numStr = "—"
        }
        let u = unit.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !u.isEmpty else { return numStr }
        return tightUnits.contains(u.lowercased()) ? "\(numStr)\(u)" : "\(numStr) \(u)"
    }

    /// Computes trend badge and tone for a ratchet metric (`status-ms 14ms ↓`, `bundle-kb 58KB slipped ↑`).
    public static func metricTrend(_ metric: FfiJobMetric) -> JobMetricTrend {
        let name = metric.name.isEmpty ? "metric" : metric.name
        let higherBetter: Bool = {
            let b = (metric.better ?? "").trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            return b.hasPrefix("high") || b.hasPrefix("up") || b.hasPrefix("more")
                || b.hasPrefix("max") || b.hasPrefix("gt")
        }()
        let valText = metricValue(metric.value, unit: metric.unit)
        let prevText = metric.prevValue.map { metricValue($0, unit: metric.unit) }
        var arrow = ""
        var state = "steady"
        if let prev = metric.prevValue, prev.isFinite, metric.value.isFinite, metric.value != prev {
            arrow = metric.value < prev ? "↓" : "↑"
            let improved = higherBetter ? metric.value > prev : metric.value < prev
            state = metric.slipped ? "slipped" : (improved ? "improved" : "slipped")
        } else if metric.slipped {
            state = "slipped"
            arrow = higherBetter ? "↓" : "↑"
        }
        let tone: Tone =
            switch state {
            case "improved": .good
            case "slipped": .bad
            default: .neutral
            }
        let arrowSuffix = arrow.isEmpty ? "" : " \(arrow)"
        let label =
            state == "slipped"
            ? "\(name) \(valText) slipped\(arrowSuffix)"
            : "\(name) \(valText)\(arrowSuffix)"
        return JobMetricTrend(
            name: name,
            valueText: valText,
            prevText: prevText,
            arrow: arrow,
            slipped: state == "slipped",
            tone: tone,
            label: label
        )
    }

    /// Groups jobs by repo in deterministic order (status repos first, then extra repos sorted alphabetically),
    /// splitting active repos from paused/disabled repos.
    public static func groupByRepo(
        jobs: [FfiJobRecord],
        repos: [FfiRepoStatus],
        lanes: [FfiLaneInfo],
        runningKeys: Set<String>,
        now nowSecs: Int64
    ) -> (active: [JobRepoGroup], paused: [JobRepoGroup]) {
        let statusByName = Dictionary(uniqueKeysWithValues: repos.map { ($0.name, $0) })
        var byRepo: [String: [FfiJobRecord]] = [:]
        for job in jobs where !job.repo.isEmpty {
            byRepo[job.repo, default: []].append(job)
        }
        var order: [String] = []
        var seen: Set<String> = []
        for repo in repos where byRepo[repo.name] != nil && seen.insert(repo.name).inserted {
            order.append(repo.name)
        }
        for name in byRepo.keys.sorted() where seen.insert(name).inserted {
            order.append(name)
        }

        var active: [JobRepoGroup] = []
        var paused: [JobRepoGroup] = []
        for repoName in order {
            let list = byRepo[repoName] ?? []
            let isPaused =
                (statusByName[repoName]?.paused ?? false)
                || (!list.isEmpty && list.allSatisfy(\.repoPaused))
                || (!list.isEmpty && list.allSatisfy { !$0.enabled })
            var running = 0
            var due = 0
            for job in list {
                let eff = effectiveStatus(for: job, lanes: lanes, runningKeys: runningKeys)
                if eff.isRunning {
                    running += 1
                } else if timing(for: job, now: nowSecs, isRunning: false).isDue {
                    due += 1
                }
            }
            let group = JobRepoGroup(
                repo: repoName,
                paused: isPaused,
                jobs: list,
                runningCount: running,
                dueCount: due
            )
            if isPaused {
                paused.append(group)
            } else {
                active.append(group)
            }
        }
        return (active, paused)
    }

    /// Recent `job-<name>` events for `(repo, jobName)`, newest first.
    public static func eventsFor(events: [FfiEventRecord], repo: String, jobName: String) -> [FfiEventRecord] {
        let target = "job-\(jobName)"
        return events
            .filter { $0.repo == repo && $0.kind == target }
            .sorted { lhs, rhs in
                if lhs.ts != rhs.ts { return lhs.ts > rhs.ts }
                return lhs.seq > rhs.seq
            }
    }

    private static func savedStatus(_ raw: String) -> String? {
        switch raw {
        case "ok", "pass", "success": "ok"
        case "error", "err", "fail", "failed": "error"
        case "skipped", "skip": "skipped"
        default: nil
        }
    }

    private static func deadLaneStatus(_ lane: FfiLaneInfo) -> String? {
        let st = lane.state.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if st.contains("fail") || st.contains("dead") || st.contains("error") || st.contains("crash") || st.contains("kill") {
            return "error"
        }
        if let exit = lane.exit {
            return exit == 0 ? "ok" : "error"
        }
        if st == "done" || st == "completed" { return "ok" }
        if dormantLaneStates.contains(st) { return nil }
        return "error"
    }

    private static func pickLane(_ candidates: [FfiLaneInfo], preferredName: String) -> FfiLaneInfo? {
        guard !candidates.isEmpty else { return nil }
        let named = preferredName.isEmpty ? [] : candidates.filter { $0.name == preferredName }
        let pool = named.isEmpty ? candidates : named
        return pool.max { ($0.since ?? 0) < ($1.since ?? 0) }
    }
}
