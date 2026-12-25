import DroverFFI
import SwiftUI

struct JobsSheet: View {
    @Environment(\.look) private var look
    @Environment(\.dismiss) private var dismiss
    @Bindable var model: BoardModel
    @State private var search = ""
    @State private var pending: FleetOpKind?
    @State private var drive = false

    private var busy: Bool {
        !model.runningJobKeys.isEmpty || model.busyIDs.contains { $0.hasPrefix("drive:") || $0.hasPrefix("op:") }
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: Metrics.sheet) {
                    scheduled
                    Divider()
                    DisclosureGroup("Fleet actions") { operations }
                }
                .padding(Metrics.sheet)
            }
            .background(Backdrop())
            .navigationTitle("Jobs")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .searchable(text: $search, prompt: "Filter jobs or repositories")
            .refreshable { await model.refresh() }
            .toolbar { Button("Done") { dismiss() }.disabled(busy) }
            .boardSheet(item: $model.selectedJob, model: model) { job in
                JobDetailSheet(job: job, model: model).environment(\.look, look)
            }
        }
        .interactiveDismissDisabled(busy)
    }

    private func scope(_ op: FleetOpKind? = nil) -> String {
        op == .housekeep ? repoFilterScope(filter: .all) : model.actionScope
    }

    private var operations: some View {
        VStack(spacing: Metrics.inline) {
            Button { drive = true } label: {
                action("Drive now", "play", scope())
            }
            .confirmationDialog("Drive · \(scope())?", isPresented: $drive, titleVisibility: .visible) {
                Button("Drive now") { Task { await model.drive(repo: model.selectedRepo) } }
            }
            ForEach(FleetOpKind.allCases) { op in
                Button { pending = op } label: { action(op.label, op.icon, scope(op)) }
                    .accessibilityHint(op.subtitle)
            }
        }
        .buttonStyle(.plain).disabled(busy)
        .confirmationDialog("\(pending?.label ?? "Run") · \(scope(pending))?",
                            isPresented: Binding(get: { pending != nil }, set: { if !$0 { pending = nil } }),
                            titleVisibility: .visible, presenting: pending) { op in
            Button(op.label) { Task { await model.runOp(op, repo: op == .housekeep ? nil : model.selectedRepo) } }
        } message: { op in Text(op.subtitle) }
    }

    private func action(_ title: String, _ icon: String, _ scope: String) -> some View {
        HStack {
            Label(title, systemImage: icon).foregroundStyle(look.palette.link)
            Spacer()
            Text(scope).font(.caption).foregroundStyle(look.palette.mute)
        }.frame(minHeight: 44).contentShape(Rectangle())
    }

    @ViewBuilder private var scheduled: some View {
        let groups = model.groupedJobs(matching: search)
        let first = (groups.active + groups.paused).first { $0.repo == model.selectedRepo }
        let paused = groups.paused.filter { $0.repo != first?.repo }
        if !model.jobsSupported {
            Text("This server does not expose scheduled jobs. Fleet actions are still available.").foregroundStyle(.secondary)
        } else if groups.active.isEmpty && groups.paused.isEmpty {
            Text(search.isEmpty ? "No scheduled jobs" : "No matching jobs").foregroundStyle(.secondary)
        } else {
            if let first { section(first) }
            ForEach(groups.active.filter { $0.repo != first?.repo }) { section($0) }
            if !paused.isEmpty {
                DisclosureGroup("Paused repositories · \(paused.count)") {
                    ForEach(paused) { section($0) }
                }
            }
        }
    }

    private func section(_ group: JobRepoGroup) -> some View {
        VStack(alignment: .leading, spacing: Metrics.inline) {
            HStack {
                Text("\(group.repo) · \(group.jobs.count)").fontWeight(.semibold)
                if group.paused { Text("Paused") }
                Spacer()
                if group.runningCount > 0 { Text("\(group.runningCount) running").foregroundStyle(look.palette.green) }
                else if group.dueCount > 0 { Text("\(group.dueCount) due").foregroundStyle(look.palette.link) }
            }.font(.subheadline).foregroundStyle(look.palette.mute)
            VStack(spacing: 0) {
                ForEach(group.jobs) { job in
                    jobRow(job)
                    if job.id != group.jobs.last?.id { RowRule() }
                }
            }.softCard(look)
        }
    }

    private func jobRow(_ job: FfiJobRecord) -> some View {
        let status = JobFormatting.effectiveStatus(for: job, lanes: model.snapshot.lanes, runningKeys: model.runningJobKeys)
        let timing = JobFormatting.timing(for: job, now: model.referenceNow, isRunning: status.isRunning)
        let cadence = JobFormatting.cadence(job.intervalSecs)
        let tint = status.tone.color(in: look.palette)
        return Button { model.selectedJob = job } label: {
            HStack(spacing: Metrics.inline) {
                WorkSignal(model: model, moving: status.isRunning && model.runningJob(status.activeLane, paused: job.repoPaused))
                    .foregroundStyle(tint)
                VStack(alignment: .leading, spacing: 4) {
                    RowTitle(title: job.job, state: status.status, tone: tint)
                    FieldLine {
                        if !cadence.isEmpty { Text(cadence) }
                        Text(timing.lastText)
                        Text(timing.nextText).foregroundStyle(timing.isDue ? look.palette.link : look.palette.mute)
                    }.foregroundStyle(look.palette.mute).font(.footnote)
                }
                Image(systemName: "chevron.right").font(.caption).foregroundStyle(look.palette.mute)
            }
            .multilineTextAlignment(.leading)
            .padding(.vertical, 6).frame(minHeight: 48)
            .contentShape(Rectangle())
        }.buttonStyle(.plain)
    }
}
