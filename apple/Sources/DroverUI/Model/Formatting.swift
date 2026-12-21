// Pure presentation formatters for timestamps, quota meters, unified diffs, ask specs, and structured events.
import DroverFFI
import Foundation

/// Presentation formatting helpers taking explicit reference timestamps for deterministic testing.
public enum Formatting {
    /// Short relative age such as `12s`, `4m`, `2h`, `3d`.
    public static func relativeAge(from epochSecs: Int64, now nowSecs: Int64) -> String {
        guard epochSecs > 0 else { return "—" }
        let delta = max(0, nowSecs - epochSecs)
        if delta < 60 { return "\(delta)s" }
        if delta < 3600 { return "\(delta / 60)m" }
        if delta < 86_400 { return "\(delta / 3600)h" }
        return "\(delta / 86_400)d"
    }

    /// Countdown until a quota window resets (e.g. `resets in 2h 14m`).
    public static func resetCountdown(resetsAt: UInt64?, now nowSecs: Int64) -> String? {
        guard let resetsAt, resetsAt > 0 else { return nil }
        let target = Int64(min(resetsAt, UInt64(Int64.max)))
        let remaining = target - nowSecs
        if remaining <= 0 { return "resetting" }
        if remaining < 60 { return "in \(remaining)s" }
        let mins = remaining / 60
        if mins < 60 { return "in \(mins)m" }
        let hours = mins / 60
        let remMins = mins % 60
        if hours < 24 {
            return remMins > 0 ? "in \(hours)h \(remMins)m" : "in \(hours)h"
        }
        let days = hours / 24
        let remHours = hours % 24
        return remHours > 0 ? "in \(days)d \(remHours)h" : "in \(days)d"
    }

    /// Expected percentage left for a quota window (`5h`, `7d`, `30d`) to draw the pace tick mark.
    public static func paceLeftFraction(window: FfiUsageWindow, now nowSecs: Int64) -> Double? {
        guard let resetsAt = window.resetsAt, resetsAt > 0 else { return nil }
        let totalSecs: Double
        switch window.label.lowercased() {
        case "5h": totalSecs = 5 * 3600
        case "7d": totalSecs = 7 * 86_400
        case "30d": totalSecs = 30 * 86_400
        default: return nil
        }
        let remaining = Double(Int64(min(resetsAt, UInt64(Int64.max))) - nowSecs)
        let fraction = remaining / totalSecs
        guard fraction > 0, fraction < 1 else { return nil }
        return fraction
    }

    /// Semantic tone for remaining quota percentage (`>= 35%` good, `15-34%` warn, `< 15%` bad).
    public static func quotaTone(leftPct: UInt32?) -> Tone {
        guard let left = leftPct else { return .neutral }
        if left >= 35 { return .good }
        if left >= 15 { return .warn }
        return .bad
    }

    /// Formats RSS bytes cleanly (`412 MB`, `1.8 GB`).
    public static func formatBytes(_ bytes: UInt64) -> String {
        if bytes < 1_024 { return "\(bytes) B" }
        let kb = Double(bytes) / 1_024.0
        if kb < 1_024 { return String(format: "%.0f KB", kb) }
        let mb = kb / 1_024.0
        if mb < 1_024 { return String(format: "%.0f MB", mb) }
        return String(format: "%.1f GB", mb / 1_024.0)
    }

    /// Short 7-character commit SHA.
    public static func shortSha(_ sha: String) -> String {
        String(sha.prefix(7))
    }

    /// Parses comma/space/#-separated blocker issue numbers (excluding `selfIssue`).
    public static func parseBlockers(_ raw: String, excluding selfIssue: UInt64? = nil) -> [UInt64] {
        var seen: Set<UInt64> = []
        var result: [UInt64] = []
        let tokens = raw.split { $0 == "," || $0.isWhitespace || $0 == "#" }
        for token in tokens {
            guard let num = UInt64(token), num > 0, num != selfIssue, seen.insert(num).inserted else { continue }
            result.append(num)
        }
        return result
    }

    /// Returns `Bool` only when a `JSONSerialization` value is an actual JSON boolean (`CFBoolean`),
    /// avoiding Swift's `NSNumber` bridging of numeric `0`/`1` into `false`/`true`.
    internal static func jsonBool(_ value: Any?) -> Bool? {
        guard let num = value as? NSNumber else { return nil }
        guard CFGetTypeID(num) == CFBooleanGetTypeID() else { return nil }
        return num.boolValue
    }

    /// Returns `false` when an `/api/v1/ops/*` JSON response explicitly reports `"ok": false`.
    public static func opsResponseSucceeded(_ json: String) -> Bool {
        guard let data = json.data(using: .utf8),
            let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
            let ok = jsonBool(obj["ok"])
        else {
            return true
        }
        return ok
    }

    /// Short human summary of an `/api/v1/ops/*` JSON response payload.
    public static func summarizeOpsResponse(label: String, json: String) -> String {
        guard let data = json.data(using: .utf8),
            let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
        else {
            return "\(label) completed"
        }
        let succeeded = jsonBool(obj["ok"]) ?? true
        let ignored: Set<String> = ["ok", "status"]
        let parts = obj.keys.sorted().compactMap { key -> String? in
            guard !ignored.contains(key), let val = obj[key] else { return nil }
            if let bool = jsonBool(val) { return "\(key)=\(bool ? "true" : "false")" }
            if let num = val as? NSNumber { return "\(key)=\(num)" }
            if let str = val as? String, !str.isEmpty { return "\(key)=\(str)" }
            if let arr = val as? [Any] { return "\(key)=\(arr.count)" }
            return nil
        }
        if !succeeded {
            return parts.isEmpty ? "\(label) failed" : "\(label) failed: \(parts.prefix(4).joined(separator: ", "))"
        }
        return parts.isEmpty ? "\(label) ok" : "\(label): \(parts.prefix(4).joined(separator: ", "))"
    }

    /// Semantic tone for a review/check verdict string (`PASS`, `APPROVED`, `CHANGES_REQUESTED`, `not approved`, etc.).
    public static func verdictTone(_ verdict: String?) -> Tone {
        guard let v = verdict?.lowercased() else { return .neutral }
        let tokens = v.split { !$0.isLetter && !$0.isNumber }.map(String.init)
        guard !tokens.isEmpty else { return .neutral }
        let isBad = tokens.contains { token in
            token == "not" || token == "no" || token == "changes" || token == "broken"
                || token == "denied" || token == "deny"
                || token == "abort" || token == "aborted" || token == "timeout"
                || token.hasPrefix("disapprov") || token.hasPrefix("unapprov")
                || token.hasPrefix("fail") || token.hasPrefix("reject") || token.hasPrefix("block")
                || token.hasPrefix("err")
        }
        if isBad { return .bad }
        let isGood = tokens.contains { token in
            token == "ok" || token == "lgtm" || token == "pass" || token == "passed"
                || token == "approve" || token == "approved" || token == "merge" || token == "merged"
                || token == "success" || token == "succeeded" || token == "clean" || token == "green"
        }
        if isGood { return .good }
        return .warn
    }
}

/// Ordered workflow stages rendered in the Issue Detail stepper.
public enum WorkflowStepState: Sendable, Equatable {
    case done, active, failed, todo
}

public struct WorkflowStep: Sendable, Identifiable, Equatable {
    public let id: String
    public let label: String
    public let state: WorkflowStepState
}

public enum WorkflowStepper {
    private static let stages: [(id: String, label: String, stages: Set<FfiIssueStage>)] = [
        ("design", "design", [.design]),
        ("architect", "arch", [.architect]),
        ("impl", "impl", [.impl, .spike, .fix]),
        ("checking", "check", [.checking]),
        ("review", "review", [.review]),
        ("verify", "verify", [.verify]),
        ("merge", "merge", [.readyToMerge, .merged]),
    ]

    public static func steps(for item: FfiQueueEntry) -> [WorkflowStep] {
        if item.stage == .merged {
            return stages.map { WorkflowStep(id: $0.id, label: $0.label, state: .done) }
        }
        let activeIdx = stages.firstIndex { $0.stages.contains(item.stage) }
        return stages.enumerated().map { idx, spec in
            let state: WorkflowStepState
            if let activeIdx {
                if idx < activeIdx {
                    state = .done
                } else if idx == activeIdx {
                    state = (item.stage == .fix || Formatting.verdictTone(item.lastVerdict) == .bad)
                        ? .failed : .active
                } else {
                    state = .todo
                }
            } else {
                state = .todo
            }
            return WorkflowStep(id: spec.id, label: spec.label, state: state)
        }
    }
}

/// Structured fields decoded from an `FfiEventRecord.dataJson` payload for the Events drawer.
public struct ParsedEventData: Sendable, Equatable {
    public struct Fact: Sendable, Identifiable, Equatable {
        public let key: String
        public let value: String
        public var id: String { key }
    }

    public struct GateResult: Sendable, Identifiable, Equatable {
        public let name: String
        public let status: String
        public var id: String { name }

        public var tone: Tone {
            let lower = status.lowercased()
            if lower == "pass" || lower == "ok" || lower == "passed" { return .good }
            if lower == "fail" || lower == "failed" || lower == "error" { return .bad }
            return .neutral
        }
    }

    public var summary: String?
    public var verdict: String?
    public var error: String?
    public var sha: String?
    public var lane: String?
    public var branch: String?
    public var prNumber: UInt64?
    public var answer: String?
    public var question: String?
    public var gates: [GateResult] = []
    public var facts: [Fact] = []
    public var prettyJson: String

    public var verdictTone: Tone {
        Formatting.verdictTone(verdict)
    }

    public static func parse(_ rawJson: String) -> ParsedEventData {
        guard let data = rawJson.data(using: .utf8),
            let root = try? JSONSerialization.jsonObject(with: data)
        else {
            return ParsedEventData(prettyJson: rawJson)
        }
        let pretty: String =
            (try? JSONSerialization.data(withJSONObject: root, options: [.prettyPrinted, .sortedKeys]))
            .flatMap { String(data: $0, encoding: .utf8) } ?? rawJson

        guard let obj = root as? [String: Any] else {
            return ParsedEventData(prettyJson: pretty)
        }

        var parsed = ParsedEventData(prettyJson: pretty)
        parsed.summary = firstString(obj, keys: ["summary", "message", "reason", "title", "note"])
        parsed.verdict = firstString(obj, keys: ["verdict", "decision", "result", "outcome"])
        parsed.error = firstString(obj, keys: ["error", "err", "failure", "stderr"])
        parsed.sha = firstString(obj, keys: ["sha", "merge_sha", "head_sha", "commit"])
        parsed.lane = firstString(obj, keys: ["lane", "lane_name"])
        parsed.branch = firstString(obj, keys: ["branch", "head_branch"])
        parsed.answer = firstString(obj, keys: ["answer", "choice"])
        parsed.question = firstString(obj, keys: ["question"])
        parsed.prNumber = firstUInt64(obj, keys: ["pr", "pr_number", "pull_request"])
        parsed.gates = extractGates(obj)

        let promoted: Set<String> = [
            "summary", "message", "reason", "title", "note", "verdict", "decision", "result", "outcome",
            "error", "err", "failure", "stderr", "gates", "checks", "answer", "choice", "question",
        ]
        parsed.facts = obj.keys.sorted().compactMap { key in
            guard !promoted.contains(key), let val = obj[key], !(val is NSNull) else { return nil }
            let rendered = stringifyScalar(val)
            guard !rendered.isEmpty else { return nil }
            return Fact(key: key, value: rendered)
        }
        return parsed
    }

    private static func firstString(_ obj: [String: Any], keys: [String]) -> String? {
        for key in keys {
            if let str = obj[key] as? String {
                let trimmed = str.trimmingCharacters(in: .whitespacesAndNewlines)
                if !trimmed.isEmpty { return trimmed }
            }
        }
        return nil
    }

    private static func firstUInt64(_ obj: [String: Any], keys: [String]) -> UInt64? {
        for key in keys {
            if let num = obj[key] as? NSNumber, Formatting.jsonBool(num) == nil {
                let val = num.int64Value
                if val > 0 { return UInt64(val) }
            }
        }
        return nil
    }

    private static func extractGates(_ obj: [String: Any]) -> [GateResult] {
        guard let rawGates = obj["gates"] ?? obj["checks"] else { return [] }
        if let dict = rawGates as? [String: Any] {
            return dict.keys.sorted().compactMap { name in
                if let str = dict[name] as? String { return GateResult(name: name, status: str) }
                if let bool = Formatting.jsonBool(dict[name]) { return GateResult(name: name, status: bool ? "pass" : "fail") }
                return nil
            }
        }
        if let arr = rawGates as? [[String: Any]] {
            return arr.compactMap { entry in
                guard let name = entry["name"] as? String ?? entry["id"] as? String else { return nil }
                if let status = entry["status"] as? String {
                    return GateResult(name: name, status: status)
                }
                if let ok = Formatting.jsonBool(entry["ok"]) {
                    return GateResult(name: name, status: ok ? "pass" : "fail")
                }
                return nil
            }
        }
        return []
    }

    private static func stringifyScalar(_ val: Any) -> String {
        if let str = val as? String { return str }
        if let bool = Formatting.jsonBool(val) { return bool ? "true" : "false" }
        if let num = val as? NSNumber { return num.stringValue }
        if let arr = val as? [String] { return arr.joined(separator: ", ") }
        return ""
    }
}

/// Parsed unified diff lines and summary statistics for inline PR diff viewing.
public struct ParsedDiff: Sendable, Equatable {
    public enum Kind: Sendable, Equatable {
        case file, meta, hunk, added, removed, context
    }

    public struct Line: Sendable, Identifiable, Equatable {
        public let id: Int
        public let kind: Kind
        public let text: String
    }

    public let lines: [Line]
    public let additions: Int
    public let deletions: Int
    public let filesChanged: Int
    public let truncated: Bool

    public static func parse(_ diff: String, maxLines: Int = 800) -> ParsedDiff {
        var result: [Line] = []
        var additions = 0
        var deletions = 0
        var files = 0
        var inHunk = false
        let rawLines = diff.split(separator: "\n", omittingEmptySubsequences: false)
        let truncated = rawLines.count > maxLines
        for (idx, sub) in rawLines.prefix(maxLines).enumerated() {
            let line = String(sub)
            let kind: Kind
            if line.hasPrefix("diff --git ") {
                kind = .file
                files += 1
                inHunk = false
            } else if line.hasPrefix("@@") {
                kind = .hunk
                inHunk = true
            } else if !inHunk,
                line.hasPrefix("+++ ") || line.hasPrefix("--- ") || line.hasPrefix("index ")
                    || line.hasPrefix("old mode ") || line.hasPrefix("new mode ")
                    || line.hasPrefix("new file mode ") || line.hasPrefix("deleted file mode ")
                    || line.hasPrefix("rename from ") || line.hasPrefix("rename to ")
                    || line.hasPrefix("similarity index ") || line.hasPrefix("Binary files ")
            {
                kind = .meta
            } else if inHunk, line.hasPrefix("\\ ") {
                kind = .meta
            } else if line.hasPrefix("+") {
                kind = .added
                additions += 1
            } else if line.hasPrefix("-") {
                kind = .removed
                deletions += 1
            } else {
                kind = .context
            }
            result.append(Line(id: idx, kind: kind, text: line))
        }
        return ParsedDiff(
            lines: result, additions: additions, deletions: deletions, filesChanged: files, truncated: truncated
        )
    }
}

/// Splits an owner ask question into lead summary, numbered open questions, and optional collapsible spec.
public struct ParsedAsk: Sendable, Equatable {
    public let lead: String
    public let openQuestions: [String]
    public let spec: String?

    public static func parse(_ raw: String) -> ParsedAsk {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        let parts = trimmed.components(separatedBy: "\n---\n")
        let head = parts.first ?? trimmed
        let spec = parts.count > 1 ? parts.dropFirst().joined(separator: "\n---\n").trimmingCharacters(in: .whitespacesAndNewlines) : nil

        var leadLines: [String] = []
        var questions: [String] = []
        for line in head.components(separatedBy: .newlines) {
            let clean = line.trimmingCharacters(in: .whitespaces)
            if clean.hasPrefix("- ") || clean.hasPrefix("* ") {
                questions.append(String(clean.dropFirst(2)))
            } else if let dotRange = clean.range(of: ". "),
                clean[..<dotRange.lowerBound].allSatisfy(\.isNumber),
                !clean[..<dotRange.lowerBound].isEmpty
            {
                questions.append(String(clean[dotRange.upperBound...]))
            } else {
                leadLines.append(line)
            }
        }
        let lead = leadLines.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
        return ParsedAsk(lead: lead.isEmpty ? trimmed : lead, openQuestions: questions, spec: spec?.isEmpty == true ? nil : spec)
    }
}
