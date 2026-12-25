// Scheduled/ratchet job detail sheet: timing, 1-tap run, ratchet metric trends + sparklines, tail output, and recent runs.
import DroverFFI
import SwiftUI

internal struct JobDetailSheet: View {
    @Environment(\.look) private var look
    @Environment(\.dismiss) private var dismiss
    let job: FfiJobRecord
    let model: BoardModel
    @State private var lane: FfiLaneInfo?
    @State private var issue: FfiQueueEntry?
    private var submitting: Bool { model.runningJobKeys.contains(job.id) }

    private var nowSecs: Int64 {
        model.snapshot.fetchedAt > 0 ? model.snapshot.fetchedAt : Int64(Date().timeIntervalSince1970)
    }

    private var effective: EffectiveJobStatus {
        JobFormatting.effectiveStatus(for: job, lanes: model.snapshot.lanes, runningKeys: model.runningJobKeys)
    }

    private var timing: JobTiming {
        JobFormatting.timing(for: job, now: nowSecs, isRunning: effective.isRunning)
    }

    private var recentEvents: [FfiEventRecord] {
        Array(JobFormatting.eventsFor(events: model.allEvents, repo: job.repo, jobName: job.job).prefix(5))
    }

    private var outputTail: String? {
        if let tail = job.lastTail?.trimmingCharacters(in: .whitespacesAndNewlines), !tail.isEmpty {
            return tail
        }
        for ev in recentEvents {
            let parsed = ParsedEventData.parse(ev.dataJson)
            if let summary = parsed.summary, !summary.isEmpty {
                return summary
            }
        }
        return nil
    }

    internal var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    headerCard
                    actionsBar

                    if let skip = job.skipReason, !skip.isEmpty {
                        VStack(alignment: .leading, spacing: 6) {
                            Text("Skip reason")
                                .font(.footnote.weight(.semibold))
                                .foregroundStyle(look.palette.mute)
                            Text(skip)
                                .mono(12)
                                .foregroundStyle(look.palette.mute)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(12)
                                .panelCard(look, radius: 12)
                        }
                    }

                    if !job.metrics.isEmpty {
                        metricsSection
                    }

                    if let summary = job.lastSummary, !summary.isEmpty {
                        VStack(alignment: .leading, spacing: 6) {
                            Text("Last summary")
                                .font(.footnote.weight(.semibold))
                                .foregroundStyle(look.palette.mute)
                            ActivityText(summary)
                        }
                    }

                    if let tail = outputTail {
                        VStack(alignment: .leading, spacing: 6) {
                            HStack {
                                Text("Recent output")
                                    .font(.footnote.weight(.semibold))
                                    .foregroundStyle(look.palette.mute)
                                Spacer()
                                Button("Copy") {
                                    Clipboard.copy(tail)
                                    model.showToast("Copied job output", tone: .good)
                                }
                                .font(.system(size: 11, weight: .semibold, design: .monospaced))
                                .foregroundStyle(look.palette.link)
                                .buttonStyle(.plain)
                            }
                            ScrollView(.horizontal, showsIndicators: true) {
                                Text(tail)
                                    .mono(11)
                                    .foregroundStyle(look.palette.foreground)
                                    .textSelection(.enabled)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                            }
                            .padding(12)
                            .panelCard(look, radius: 12)
                        }
                    }

                    if !recentEvents.isEmpty {
                        recentRunsSection
                    }
                }
                .padding(16)
            }
            .background(Backdrop())
            .boardSheet(item: $lane, model: model) { LaneDetailSheet(lane: $0, model: model) }
            .boardSheet(item: $issue, model: model) { IssueDetailSheet(entry: $0, model: model) }
            .interactiveDismissDisabled(submitting)
            .navigationTitle("\(job.repo) · \(job.job)")
            #if os(iOS)
                .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }.disabled(submitting)
                }
            }
        }
    }

    private var headerCard: some View {
        let toneTag = JobFormatting.toneTag(for: job)
        let cadence = JobFormatting.cadence(job.intervalSecs)
        return VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Circle()
                    .fill(effective.tone.color(in: look.palette))
                    .frame(width: 8, height: 8)
                Text(job.job)
                    .mono(15, .bold)
                    .foregroundStyle(look.palette.foreground)
                if let tag = toneTag {
                    TagBadge(text: tag.text, tone: tag.tone)
                }
                if !cadence.isEmpty {
                    TagBadge(text: "every \(cadence)", tone: .neutral)
                }
                TagBadge(text: effective.status, tone: effective.tone)
                Spacer()
            }

            if !job.enabled || job.repoPaused {
                HStack(spacing: 6) {
                    if !job.enabled { TagBadge(text: "disabled", tone: .neutral) }
                    if job.repoPaused { TagBadge(text: "repo paused", tone: .neutral) }
                }
            }

            VStack(alignment: .leading, spacing: 4) {
                Text("Last run: \(formattedLastRun)")
                    .mono(12)
                    .foregroundStyle(look.palette.mute)
                Text("Next run: \(formattedNextRun)")
                    .mono(12)
                    .foregroundStyle(timing.isDue ? look.palette.link : look.palette.mute)
            }
        }
        .padding(13)
        .panelCard(look, radius: 14)
    }

    private var actionsBar: some View {
        HStack(spacing: 10) {
            Button {
                Task { await model.runJob(job) }
            } label: {
                HStack(spacing: 6) {
                    if effective.isRunning {
                        WorkSignal(model: model, moving: model.runningJob(effective.activeLane, paused: job.repoPaused))
                    } else {
                        Image(systemName: "play.fill")
                            .font(.system(size: 11, weight: .bold))
                    }
                    Text(effective.isRunning ? "Running" : "Run Now")
                        .mono(12, .bold)
                }
                .foregroundStyle(effective.isRunning ? look.palette.mute : look.palette.green)
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .surface(look, radius: 10, interactive: true)
            }
            .buttonStyle(.plain)
            .disabled(effective.isRunning)

            if let laneName = effective.activeLane {
                Button {
                    lane = model.snapshot.lanes.first { $0.name == laneName }
                } label: {
                    Label("Lane Log", systemImage: "terminal")
                        .font(.footnote.weight(.semibold))
                        .foregroundStyle(look.palette.link)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 8)
                        .panelCard(look, radius: 10)
                }
                .buttonStyle(.plain)
            }

            if let openIssue = job.openIssue {
                if let entry = model.snapshot.queue.first(where: { $0.repo == job.repo && $0.issue == openIssue.number }) {
                    Button("Issue #\(openIssue.number)", systemImage: "number") { issue = entry }
                        .font(.footnote.weight(.semibold)).foregroundStyle(look.palette.link)
                } else if let url = model.forgeLink(.issue, repo: job.repo, number: openIssue.number, url: openIssue.url) {
                    Link("Issue #\(openIssue.number)", destination: url).foregroundStyle(look.palette.link)
                } else {
                    Text("#\(openIssue.number) \(openIssue.title)").font(.footnote)
                }
            }
            Spacer()
        }
    }

    private var metricsSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Ratchet metrics (\(job.metrics.count))")
                .font(.footnote.weight(.semibold))
                .foregroundStyle(look.palette.mute)

            ForEach(job.metrics) { metric in
                let trend = JobFormatting.metricTrend(metric)
                VStack(alignment: .leading, spacing: 6) {
                    HStack(alignment: .firstTextBaseline) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(trend.name)
                                .mono(13, .bold)
                                .foregroundStyle(look.palette.foreground)
                            Text(metricSubtitle(metric: metric, trend: trend))
                                .mono(11)
                                .foregroundStyle(look.palette.mute)
                        }
                        Spacer()
                        Text("\(trend.valueText)\(trend.slipped ? " slipped" : "")\(trend.arrow.isEmpty ? "" : " \(trend.arrow)")")
                            .mono(13, .bold)
                            .foregroundStyle(trend.tone.color(in: look.palette))
                    }

                    if metric.history.count >= 2 {
                        JobMetricSparkline(values: metric.history, tint: trend.tone.color(in: look.palette))
                            .frame(height: 28)
                    }
                }
                .padding(12)
                .panelCard(look, radius: 12)
            }
        }
    }

    private var recentRunsSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Recent runs (\(recentEvents.count))")
                .font(.footnote.weight(.semibold))
                .foregroundStyle(look.palette.mute)

            ForEach(recentEvents) { ev in
                let parsed = ParsedEventData.parse(ev.dataJson)
                HStack(spacing: 8) {
                    Text(parsed.verdict ?? ev.kind)
                        .mono(12, .bold)
                        .foregroundStyle(look.palette.foreground)
                    if let summary = parsed.summary, !summary.isEmpty {
                        Text(summary)
                            .mono(11)
                            .foregroundStyle(look.palette.mute)
                            .lineLimit(1)
                    }
                    Spacer()
                    Text(Formatting.relativeAge(from: ev.ts, now: nowSecs))
                        .mono(11)
                        .foregroundStyle(look.palette.mute)
                }
                .padding(10)
                .panelCard(look, radius: 10)
            }
        }
    }

    private var formattedLastRun: String {
        guard let last = job.lastRunAt, last > 0 else { return "never run" }
        let date = Date(timeIntervalSince1970: TimeInterval(last))
        return "\(timing.lastText) (\(date.formatted(date: .abbreviated, time: .shortened)))"
    }

    private var formattedNextRun: String {
        if timing.isDue { return "due now" }
        if let next = job.nextRunAt, next > 0, !effective.isRunning, job.enabled, !job.repoPaused {
            let date = Date(timeIntervalSince1970: TimeInterval(next))
            return "\(timing.nextText) (\(date.formatted(date: .abbreviated, time: .shortened)))"
        }
        return timing.nextText
    }

    private func metricSubtitle(metric: FfiJobMetric, trend: JobMetricTrend) -> String {
        let prev = trend.prevText.map { "prev \($0)" } ?? "initial baseline"
        if let better = metric.better, !better.isEmpty {
            return "\(prev) · \(better) is better"
        }
        return prev
    }
}

/// Compact inline polyline sparkline for ratchet metric history.
internal struct JobMetricSparkline: View {
    let values: [Double]
    let tint: Color

    internal var body: some View {
        GeometryReader { geo in
            let finite = values.filter(\.isFinite)
            if finite.count >= 2 {
                let minV = finite.min() ?? 0
                let maxV = finite.max() ?? 1
                let span = max(maxV - minV, 1e-9)
                let stepX = geo.size.width / CGFloat(finite.count - 1)
                Path { path in
                    for (idx, val) in finite.enumerated() {
                        let x = CGFloat(idx) * stepX
                        let normalized = maxV == minV ? 0.5 : (val - minV) / span
                        let y = geo.size.height - (CGFloat(normalized) * (geo.size.height - 4) + 2)
                        if idx == 0 {
                            path.move(to: CGPoint(x: x, y: y))
                        } else {
                            path.addLine(to: CGPoint(x: x, y: y))
                        }
                    }
                }
                .stroke(tint, style: StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round))
            }
        }
    }
}
