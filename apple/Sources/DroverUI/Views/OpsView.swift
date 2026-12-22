// Ops & Jobs tab: 1-tap Fleet Ops (`drive`, `housekeep`, `mirror-sync`, `mirror-watch`, `jobs-run`),
// scheduled/ratchet job rows with metrics/run times/individual execution, repos, and Setup Gaps.
import DroverFFI
import SwiftUI

internal struct OpsView: View {
    @Environment(\.look) private var look
    let model: BoardModel
    @State private var pausedJobsExpanded: Bool = false

    private var nowSecs: Int64 {
        model.snapshot.fetchedAt > 0 ? model.snapshot.fetchedAt : Int64(Date().timeIntervalSince1970)
    }

    internal var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 16) {
                AskStripView(model: model)

                fleetOpsSection
                    .padding(.horizontal, 16)

                scheduledJobsSection
                    .padding(.horizontal, 16)

                reposSection
                    .padding(.horizontal, 16)

                setupSummarySection
                    .padding(.horizontal, 16)
            }
            .padding(.bottom, 28)
        }
        .background(Backdrop())
        .refreshable { await model.refresh() }
    }

    private var fleetOpsSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Fleet operations")
                .font(.footnote.weight(.semibold))
                .foregroundStyle(look.palette.mute)

            Button {
                Task { await model.drive(repo: model.selectedRepo) }
            } label: {
                HStack(spacing: 10) {
                    Image(systemName: "play.circle.fill")
                        .font(.system(size: 20))
                        .foregroundStyle(look.palette.green)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(model.selectedRepo.map { "Drive \($0)" } ?? "Drive Entire Fleet")
                            .ui(14, .semibold, look)
                            .foregroundStyle(look.palette.foreground)
                        Text("Run an immediate scheduler tick for queued issues and ready PRs")
                            .ui(12, .regular, look)
                            .foregroundStyle(look.palette.mute)
                    }
                    Spacer()
                    if model.busyIDs.contains("drive:\(model.selectedRepo ?? "all")") {
                        ProgressView().controlSize(.small)
                    } else {
                        TagBadge(text: "run", tone: .good)
                    }
                }
                .padding(13)
                .surface(look, radius: 14, interactive: true)
            }
            .buttonStyle(.plain)

            LazyVGrid(columns: [GridItem(.adaptive(minimum: 155), spacing: 10)], spacing: 10) {
                ForEach(FleetOpKind.allCases) { op in
                    let busy = model.busyIDs.contains("op:\(op.rawValue)")
                    Button {
                        Task { await model.runOp(op, repo: model.selectedRepo) }
                    } label: {
                        VStack(alignment: .leading, spacing: 6) {
                            HStack {
                                Image(systemName: op.icon)
                                    .font(.system(size: 16, weight: .semibold))
                                    .foregroundStyle(look.palette.cyan)
                                Spacer()
                                if busy {
                                    ProgressView().controlSize(.small)
                                } else {
                                    Label("Run", systemImage: "play")
                                        .mono(10, .bold)
                                        .foregroundStyle(look.palette.link)
                                }
                            }
                            Text(op.label)
                                .ui(14, .semibold, look)
                                .foregroundStyle(look.palette.foreground)
                            Text(op.subtitle)
                                .ui(11, .regular, look)
                                .foregroundStyle(look.palette.mute)
                                .lineLimit(2)
                                .multilineTextAlignment(.leading)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(12)
                        .panelCard(look, radius: 12)
                    }
                    .buttonStyle(.plain)
                    .disabled(busy)
                }
            }
        }
    }

    private var scheduledJobsSection: some View {
        let grouped = model.groupedJobs(now: nowSecs)
        return VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("Scheduled jobs & ratchets")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(look.palette.mute)
                Spacer()
                if model.runningJobsCount > 0 {
                    TagBadge(text: "\(model.runningJobsCount) running", tone: .accent)
                }
            }

            if !model.jobsSupported {
                HStack(spacing: 10) {
                    Image(systemName: "clock.badge.questionmark")
                        .font(.system(size: 16))
                        .foregroundStyle(look.palette.amber)
                    Text("Scheduled jobs list (`/api/v1/jobs`) is not exposed by this Drover server yet — fleet ops above remain available.")
                        .ui(12, .regular, look)
                        .foregroundStyle(look.palette.mute)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(12)
                .panelCard(look, radius: 12)
            } else if let selectedRepo = model.selectedRepo {
                let target = (grouped.active + grouped.paused).first { $0.repo == selectedRepo }
                if let group = target {
                    jobGroupView(group, showPausedBadge: group.paused)
                } else {
                    EmptyStateCard(
                        icon: "clock.arrow.circlepath",
                        title: "No scheduled jobs for \(selectedRepo)",
                        subtitle: "Clear the repository filter to inspect jobs across other repos."
                    )
                }
            } else if grouped.active.isEmpty && grouped.paused.isEmpty {
                EmptyStateCard(
                    icon: "clock.arrow.circlepath",
                    title: "No scheduled jobs configured",
                    subtitle: "Ratchet and maintenance jobs reported by /api/v1/jobs appear here."
                )
            } else {
                ForEach(grouped.active) { group in
                    jobGroupView(group, showPausedBadge: false)
                }

                if !grouped.paused.isEmpty {
                    Button {
                        pausedJobsExpanded.toggle()
                    } label: {
                        HStack(spacing: 6) {
                            Image(systemName: pausedJobsExpanded ? "chevron.down" : "chevron.right")
                                .font(.system(size: 11, weight: .bold))
                            Text("Paused repos (\(grouped.paused.count))")
                                .mono(12, .semibold)
                            Spacer()
                        }
                        .foregroundStyle(look.palette.mute)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 8)
                        .panelCard(look, radius: 10)
                    }
                    .buttonStyle(.plain)

                    if pausedJobsExpanded {
                        ForEach(grouped.paused) { group in
                            jobGroupView(group, showPausedBadge: true)
                        }
                    }
                }
            }
        }
    }

    private func jobGroupView(_ group: JobRepoGroup, showPausedBadge: Bool) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Text("\(group.repo) (\(group.jobs.count))")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(look.palette.mute)
                if showPausedBadge {
                    TagBadge(text: "paused", tone: .warn)
                }
                if group.runningCount > 0 {
                    TagBadge(text: "\(group.runningCount)▶", tone: .accent)
                } else if group.dueCount > 0 {
                    TagBadge(text: "\(group.dueCount) due", tone: .warn)
                }
                Spacer()
            }

            ForEach(group.jobs) { job in
                jobRowView(job)
            }
        }
    }

    private func jobRowView(_ job: FfiJobRecord) -> some View {
        let eff = JobFormatting.effectiveStatus(for: job, lanes: model.snapshot.lanes, runningKeys: model.runningJobKeys)
        let toneTag = JobFormatting.toneTag(for: job)
        let cadence = JobFormatting.cadence(job.intervalSecs)
        let timing = JobFormatting.timing(for: job, now: nowSecs, isRunning: eff.isRunning)
        let trends = job.metrics.map(JobFormatting.metricTrend)

        return HStack(alignment: .top, spacing: 10) {
            Button {
                if eff.isRunning, let lane = eff.activeLane {
                    model.jumpToLane(named: lane)
                } else {
                    model.selectedJob = job
                }
            } label: {
                HStack(alignment: .top, spacing: 10) {
                    WorkSignal(model: model, moving: eff.isRunning && model.runningJob(eff.activeLane, paused: job.repoPaused))
                        .foregroundStyle(eff.tone.color(in: look.palette))
                        .padding(.top, 4)

                    VStack(alignment: .leading, spacing: 5) {
                        HStack(spacing: 6) {
                            Text(job.job)
                                .mono(13, .bold)
                                .foregroundStyle(look.palette.foreground)
                            if let tag = toneTag {
                                TagBadge(text: tag.text, tone: tag.tone)
                            }
                            if !cadence.isEmpty {
                                Text(cadence)
                                    .mono(11)
                                    .foregroundStyle(look.palette.mute)
                            }
                            TagBadge(text: eff.status, tone: eff.tone)
                        }

                        HStack(spacing: 4) {
                            Text(timing.lastText)
                                .mono(11)
                                .foregroundStyle(look.palette.mute)
                            Text("·")
                                .mono(11)
                                .foregroundStyle(look.palette.mute)
                            Text(timing.nextText)
                                .mono(11, timing.isDue ? .bold : .regular)
                                .foregroundStyle(timing.isDue ? look.palette.amber : look.palette.mute)
                        }

                        if !trends.isEmpty {
                            ScrollView(.horizontal, showsIndicators: false) {
                                HStack(spacing: 6) {
                                    ForEach(trends, id: \.name) { trend in
                                        TagBadge(text: trend.label, tone: trend.tone)
                                    }
                                }
                            }
                        } else if eff.status == "skipped" || !(job.skipReason ?? "").isEmpty {
                            let reason = (job.skipReason ?? "skipped").replacingOccurrences(of: "skip: ", with: "")
                            Text("skip: \(reason)")
                                .mono(11)
                                .foregroundStyle(look.palette.mute)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            .buttonStyle(.plain)

            VStack(alignment: .trailing, spacing: 6) {
                Button {
                    Task { await model.runJob(job) }
                } label: {
                    if eff.isRunning {
                        HStack(spacing: 4) {
                            Text("Running")
                                .mono(11, .semibold)
                        }
                        .foregroundStyle(look.palette.cyan)
                        .padding(.horizontal, 9)
                        .padding(.vertical, 5)
                        .panelCard(look, radius: 8)
                    } else {
                        Label("Run", systemImage: "play")
                            .font(.footnote.weight(.semibold))
                            .foregroundStyle(look.palette.link)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 5)
                            .panelCard(look, radius: 8)
                    }
                }
                .buttonStyle(.plain)
                .disabled(eff.isRunning)

                if let openIssue = job.openIssue {
                    Button {
                        model.openJobIssue(openIssue, repo: job.repo)
                    } label: {
                        Text("#\(openIssue.number)")
                            .mono(10, .bold)
                            .foregroundStyle(look.palette.link)
                            .padding(.horizontal, 7)
                            .padding(.vertical, 3)
                            .panelCard(look, radius: 6)
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        .padding(12)
        .panelCard(look, radius: 12)
        .opacity(job.enabled ? 1.0 : 0.65)
    }

    private var reposSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Repositories (\(model.repos.count))")
                .font(.footnote.weight(.semibold))
                .foregroundStyle(look.palette.mute)

            if model.repos.isEmpty {
                EmptyStateCard(
                    icon: "folder",
                    title: "No repositories reported",
                    subtitle: "Connect to a Drover server to manage repo caps and pause states."
                )
            } else {
                ForEach(model.repos) { repo in
                    HStack(spacing: 10) {
                        VStack(alignment: .leading, spacing: 4) {
                            HStack(spacing: 6) {
                                Text(repo.name)
                                    .mono(13, .bold)
                                    .foregroundStyle(look.palette.foreground)
                                TagBadge(text: repo.integration, tone: .neutral)
                                if repo.paused {
                                    TagBadge(text: "paused", tone: .warn)
                                }
                                if repo.recoveryActive {
                                    TagBadge(text: "recovery", tone: .bad)
                                }
                            }
                            Text("\(repo.inFlight) in flight · \(repo.effectiveCap) slots · \(model.queuedCount(for: repo.name)) queued · \(repo.maxRounds) max rounds")
                                .mono(11)
                                .foregroundStyle(look.palette.mute)
                        }
                        Spacer()
                        Button(repo.paused ? "Resume" : "Pause") {
                            Task { await model.toggleRepoPause(repo) }
                        }
                        .font(.footnote.weight(.semibold))
                        .foregroundStyle(repo.paused ? look.palette.green : look.palette.amber)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 6)
                        .panelCard(look, radius: 8)
                        .buttonStyle(.plain)
                    }
                    .padding(12)
                    .panelCard(look, radius: 12)
                }
            }
        }
    }

    private var setupSummarySection: some View {
        let readiness = model.setupReadiness
        return VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("Setup & readiness")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(look.palette.mute)
                Spacer()
                Button("Inspect All") { model.showSetup = true }
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(look.palette.link)
                    .buttonStyle(.plain)
            }

            Button { model.showSetup = true } label: {
                HStack(spacing: 10) {
                    Image(systemName: readiness.iconName)
                        .font(.system(size: 18))
                        .foregroundStyle(setupColor(for: readiness))
                    VStack(alignment: .leading, spacing: 2) {
                        Text(readiness.headline)
                            .ui(14, .semibold, look)
                            .foregroundStyle(look.palette.foreground)
                        Text(readiness.detail)
                            .ui(12, .regular, look)
                            .foregroundStyle(look.palette.mute)
                    }
                    Spacer()
                    Image(systemName: "chevron.right")
                        .font(.system(size: 12, weight: .bold))
                        .foregroundStyle(look.palette.mute)
                }
                .padding(13)
                .panelCard(look, radius: 12)
            }
            .buttonStyle(.plain)
        }
    }

    private func setupColor(for readiness: SetupReadiness) -> Color {
        switch readiness {
        case .unavailable, .unscanned:
            look.palette.mute
        case .partial:
            look.palette.cyan
        case .ready:
            look.palette.green
        case .gaps(_, let required):
            required > 0 ? look.palette.red : look.palette.amber
        }
    }
}
