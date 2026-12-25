// Issue detail sheet: workflow stage stepper, queue controls, blocker editor, verdict history, and inline PR diff.
import DroverFFI
import SwiftUI

internal struct IssueDetailSheet: View {
    @Environment(\.look) private var look
    let entry: FfiQueueEntry
    let model: BoardModel

    @State private var blockersText: String
    @State private var prDiff: LoadedDiff?
    @State private var prLoading = false
    @State private var prError: String?
    @State private var showDiff = false
    @State private var removing = false
    @State private var edited = false
    @State private var lane: FfiLaneInfo?
    @State private var requests = false
    private var busy: Bool {
        ["queue", "park", "rm", "blk"].contains { model.busyIDs.contains("\($0):\(entry.id)") }
    }
    @State private var original: [UInt64]

    internal init(entry: FfiQueueEntry, model: BoardModel) {
        self.entry = entry
        self.model = model
        _original = State(initialValue: entry.blockedBy)
        _blockersText = State(initialValue: entry.blockedBy.map { "#\($0)" }.joined(separator: ", "))
    }

    private var liveEntry: FfiQueueEntry {
        model.snapshot.queue.first(where: { $0.id == entry.id }) ?? entry
    }

    internal var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    headerCard
                    let verdicts = model.presentation(for: liveEntry)?.verdicts ?? []
                    let failed = verdicts.first?.tone == .bad
                    if failed, let latest = verdicts.first { review(latest) }
                    if let context = issue?.body, !context.isEmpty {
                        Text("Description").font(.subheadline.weight(.medium)).foregroundStyle(look.palette.mute)
                        ActivityText(context)
                    }
                    if active {
                        Divider()
                        DisclosureGroup("Queue actions") {
                            actionsCard.disabled(edited || busy)
                            if issue?.state != "closed" { blockersCard.disabled(busy) }
                        }
                    } else {
                        Text("This item is no longer in the queue.").font(.footnote)
                    }
                    Divider()
                    DisclosureGroup("Technical details") {
                        technical
                        workflowBar
                        if let checks = model.presentation(for: liveEntry)?.checks { report(checks) }
                        if let prNumber = liveEntry.prNumber { prDiffCard(prNumber: prNumber) }
                    }
                    let past = Array(verdicts.dropFirst(failed ? 1 : 0))
                    if !past.isEmpty {
                        Divider()
                        DisclosureGroup("Review history · \(past.count)") {
                            ForEach(Array(past.enumerated()), id: \.offset) { _, verdict in review(verdict) }
                        }
                    }
                }
                .padding(16)
            }
            .background(Backdrop())
            .navigationTitle("\(liveEntry.repo)#\(liveEntry.issue)")
            #if os(iOS)
                .navigationBarTitleDisplayMode(.inline)
            #endif
            .confirmationDialog("Remove \(entry.id) from the queue?", isPresented: $removing, titleVisibility: .visible) {
                Button("Remove from queue", role: .destructive) {
                    if active { Task { await model.removeFromQueue(liveEntry) } }
                }
            }
            .onChange(of: liveEntry.blockedBy) {
                if !edited { loadBlockers() }
            }
            .onChange(of: liveEntry.prNumber) { prDiff = nil; showDiff = false; prError = nil }
            .modifier(SheetEdits(dirty: edited, pending: busy, label: "Done", model: model))
            .boardSheet(item: $lane, model: model) { LaneDetailSheet(lane: $0, model: model) }
            .boardSheet(isPresented: $requests, model: model) { RequestsSheet(model: model) }
        }
    }

    private func review(_ verdict: FfiVerdict) -> some View {
        VStack(alignment: .leading, spacing: Metrics.inline) {
            HStack {
                Text(verdict.kind.replacingOccurrences(of: "-", with: " ").capitalized)
                Text(verdict.verdict).foregroundStyle(verdict.tone.color(look.palette))
                Spacer()
                Text(Formatting.relativeAge(from: verdict.ts, now: model.referenceNow))
                    .font(.caption).foregroundStyle(look.palette.mute)
            }.font(.subheadline.weight(.medium))
            if !verdict.body.isEmpty { ActivityText(verdict.body) }
        }.padding(.vertical, Metrics.inline)
    }

    private func report(_ checks: FfiChecks) -> some View {
        VStack(alignment: .leading, spacing: Metrics.inline) {
            Text(checks.heading).fontWeight(.semibold).foregroundStyle(checks.tone.color(look.palette))
            if !checks.summary.isEmpty { Text(checks.summary).foregroundStyle(look.palette.mute) }
            ForEach(Array(checks.gates.enumerated()), id: \.offset) { _, gate in
                HStack {
                    Text(verbatim: gate.name).monospaced()
                    Spacer()
                    Text("\(gate.status) \(gate.time)").foregroundStyle(gate.tone.color(look.palette))
                }
            }
            if !checks.tail.isEmpty {
                DisclosureGroup("Check output") {
                    Button("Copy", systemImage: FfiIcon.copy.symbol) { Clipboard.copy(checks.tail) }
                    ScrollView(.horizontal) {
                        Text(verbatim: checks.tail).monospaced().textSelection(.enabled)
                    }
                }
            }
        }.font(.footnote).padding(.vertical, Metrics.row)
    }

    private var issue: FfiFleetIssue? {
        model.snapshot.issues.first { $0.repo == entry.repo && $0.number == entry.issue }
    }
    private var active: Bool {
        model.snapshot.queue.contains { $0.id == entry.id && $0.stage != .closed && $0.stage != .merged }
    }

    private func loadBlockers() {
        original = liveEntry.blockedBy
        blockersText = original.map { "#\($0)" }.joined(separator: ", ")
        edited = false
    }

    private var headerCard: some View {
        let info = model.presentation(for: liveEntry)
        let stage = stageSignal(stage: liveEntry.stage)
        return VStack(alignment: .leading, spacing: Metrics.inline) {
            RowTitle(title: liveEntry.title ?? issue?.title ?? entry.id,
                     state: liveEntry.prDraft ? "Draft · \(stage.label)" : stage.label,
                     tone: stage.tone.color(look.palette), expanded: true)
            FieldLine {
                if let url = model.forgeLink(.issue, repo: liveEntry.repo, number: liveEntry.issue, url: liveEntry.issueUrl) {
                    Link(destination: url) { Label("Issue #\(liveEntry.issue)", systemImage: "circle.dotted") }.foregroundStyle(look.palette.link)
                }
                if let number = liveEntry.prNumber,
                   let url = model.forgeLink(.pull, repo: liveEntry.repo, number: number, url: liveEntry.prUrl) {
                    Link(destination: url) { Label("PR #\(number)", systemImage: FfiIcon.pull.symbol) }.foregroundStyle(look.palette.link)
                }
            }.foregroundStyle(look.palette.mute).font(.footnote)
            let provider = model.repos.first { $0.name == liveEntry.repo }?.provider ?? ""
            let places = [info?.status.machine, repoHost(provider: provider)].compactMap(\.self)
            if !places.isEmpty {
                FieldLine(spacing: Metrics.row) {
                    ForEach(places, id: \.caption) { PlaceBadge($0, captioned: true) }
                }.foregroundStyle(look.palette.mute).font(.footnote)
            }
            if let done = model.snapshot.recentDone.first(where: { $0.repo == entry.repo && $0.issue == entry.issue }) {
                FieldLine {
                    Label("Merged", systemImage: FfiIcon.merge.symbol).foregroundStyle(look.palette.green)
                    if let sha = done.mergeSha { Text(Formatting.shortSha(sha)).monospaced().textSelection(.enabled) }
                    Text(Formatting.relativeAge(from: done.mergedAt, now: model.referenceNow))
                }.foregroundStyle(look.palette.mute).font(.footnote)
            }
            BundleDetail(model: model, entry: liveEntry)
            QueueReasons(model: model, entry: liveEntry)
            if let info, info.checksRunning, info.status.moving, model.fresh(at: .now) {
                let age = info.status.started.map { " · " + Formatting.relativeAge(from: $0, now: model.referenceNow) } ?? ""
                Label("Checks running" + age, systemImage: info.status.phase.icon.symbol)
                    .foregroundStyle(look.palette.cyan).font(.subheadline.weight(.medium))
            }
            if model.openAsks.contains(where: { $0.repo == entry.repo && $0.issue == entry.issue }) {
                Button("Needs you", systemImage: FfiIcon.alert.symbol) { requests = true }.foregroundStyle(look.palette.need)
            }
        }
    }

    private var technical: some View {
        VStack(alignment: .leading, spacing: Metrics.inline) {
            FieldLine {
                if liveEntry.isSpike { Text("Spike").foregroundStyle(look.palette.link) }
                if liveEntry.round > 0 {
                    let cap = model.maxRounds(for: liveEntry.repo)
                    Text(cap > 0 ? "Round \(liveEntry.round)/\(cap)" : "Round \(liveEntry.round)")
                }
                if let verdict = liveEntry.lastVerdict, !verdict.isEmpty {
                    Text(verdict).foregroundStyle(Formatting.verdictTone(verdict).color(in: look.palette))
                }
                if let head = liveEntry.headSha { Text(Formatting.shortSha(head)).font(.system(.caption, design: .monospaced)) }
                if let lane = liveEntry.lane { Text(lane).monospaced() }
                if let labels = issue?.labels, !labels.isEmpty { Text(labels.joined(separator: " · ")) }
            }.font(.footnote).foregroundStyle(look.palette.mute)
            if !liveEntry.failedHeads.isEmpty {
                DisclosureGroup("Failed revisions · \(liveEntry.failedHeads.count)") {
                    ForEach(liveEntry.failedHeads, id: \.self) { Text($0).font(.system(.caption, design: .monospaced)) }
                }
            }
        }
    }

    @ViewBuilder private var workflowBar: some View {
        if let ui = model.presentation(for: liveEntry) {
            FieldLine {
                ForEach(ui.steps, id: \.label) { step in
                    let color: Color = switch step.state {
                    case .done: look.palette.green
                    case .active: look.palette.link
                    case .fail: look.palette.red
                    case .todo: look.palette.mute
                    }
                    HStack(spacing: 3) {
                        if step.state == .done { Image(systemName: "checkmark") }
                        if step.state == .fail { Image(systemName: "xmark") }
                        Text(step.label)
                    }.foregroundStyle(color)
                }
            }.font(.footnote).accessibilityLabel("Workflow")
        }
    }

    private var actionsCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Actions")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(look.palette.mute)

            if issue?.state != "closed" {
                HStack(spacing: 8) {
                actionButton("Move to Top", icon: "arrow.up.to.line", tone: .accent) {
                    Task { await model.moveToTop(liveEntry) }
                }
                actionButton(
                    liveEntry.stage == .parked ? "Unpark" : "Park",
                    icon: liveEntry.stage == .parked ? "play.fill" : "pause.fill",
                    tone: .accent
                ) {
                    Task { await model.togglePark(liveEntry) }
                }
                }
            }

            HStack(spacing: 8) {
                if let lane = liveEntry.lane, !lane.isEmpty {
                    actionButton("Lane Logs", icon: "terminal", tone: .accent) {
                        self.lane = model.snapshot.lanes.first { $0.name == lane }
                    }
                }
                actionButton("Remove", icon: "trash", tone: .bad) {
                    removing = true
                }
            }
        }

    }

    private func actionButton(_ title: String, icon: String, tone: Tone, action: @escaping () -> Void) -> some View {
        let color = tone.color(in: look.palette)

        return Button(action: action) {
            Label(title, systemImage: icon)
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(color)
                .frame(maxWidth: .infinity)
                .padding(.vertical, 10)


        }
        .buttonStyle(.plain)
    }

    private var blockersCard: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Prerequisites")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(look.palette.mute)
            if edited && original != liveEntry.blockedBy {
                Button("Prerequisites changed. Load latest") { loadBlockers() }.foregroundStyle(look.palette.red)
            }
            HStack(spacing: 8) {
                TextField("e.g. #49, #50 (empty to clear)", text: $blockersText)
                    .textFieldStyle(.plain)
                    .mono(13)
                    .onChange(of: blockersText) { edited = blockersText != original.map { "#\($0)" }.joined(separator: ", ") }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 8)
                    .background(look.palette.background, in: RoundedRectangle(cornerRadius: look.radius(8)))
                    .overlay(RoundedRectangle(cornerRadius: look.radius(8)).strokeBorder(look.palette.edge, lineWidth: 1))
                Button("Save") {
                    let parsed = Formatting.parseBlockers(blockersText, excluding: liveEntry.issue)
                    guard active && original == liveEntry.blockedBy else { return }
                    guard blockersText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !parsed.isEmpty else {
                        model.showToast("Enter valid issue numbers or clear the field", tone: .bad)
                        return
                    }
                    Task {
                        await model.setBlockers(liveEntry, blockers: parsed)
                        if liveEntry.blockedBy == parsed { loadBlockers() }
                    }
                }
                .disabled(original != liveEntry.blockedBy || !edited)
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(look.palette.background)
                .padding(.horizontal, 14)
                .padding(.vertical, 8)
                .background(look.palette.lead, in: RoundedRectangle(cornerRadius: look.radius(8)))
                .buttonStyle(.plain)
            }
        }

    }

    private func prDiffCard(prNumber: UInt64) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("Pull request #\(prNumber)")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(look.palette.mute)
                Spacer()
                Button(showDiff ? "Hide Diff" : "Load Diff") {
                    if showDiff {
                        showDiff = false
                    } else {
                        showDiff = true
                        if prDiff == nil { loadDiff(prNumber: prNumber) }
                    }
                }
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(look.palette.link)
                .buttonStyle(.plain)
            }

            if showDiff {
                if prLoading {
                    ProgressView("Fetching diff…")
                        .mono(12)
                } else if let err = prError {
                    Text(err).ui(12, .regular, look).foregroundStyle(look.palette.red)
                } else if let prDiff {
                    DiffViewer(diff: prDiff, link: model.forgeLink(
                        .diff, repo: liveEntry.repo, number: prNumber, url: liveEntry.prUrl))
                }
            }
        }

    }

    private func loadDiff(prNumber: UInt64) {
        prLoading = true
        prError = nil
        Task {
            defer { prLoading = false }
            do {
                let diff = await LoadedDiff.parse(try await model.fetchPrDiff(repo: liveEntry.repo, number: prNumber))
                if liveEntry.prNumber == prNumber { prDiff = diff }
            } catch {
                prError = error.localizedDescription
            }
        }
    }
}
