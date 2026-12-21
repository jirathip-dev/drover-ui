// Issue detail sheet: workflow stage stepper, queue controls, blocker editor, verdict history, and inline PR diff.
import DroverFFI
import SwiftUI

internal struct IssueDetailSheet: View {
    @Environment(\.look) private var look
    @Environment(\.dismiss) private var dismiss
    let entry: FfiQueueEntry
    let model: BoardModel

    @State private var blockersText: String
    @State private var prDiffText: String?
    @State private var prLoading = false
    @State private var prError: String?
    @State private var showDiff = false

    internal init(entry: FfiQueueEntry, model: BoardModel) {
        self.entry = entry
        self.model = model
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
                    workflowBar
                    actionsCard
                    blockersCard
                    if let prNumber = liveEntry.prNumber {
                        prDiffCard(prNumber: prNumber)
                    }
                }
                .padding(16)
            }
            .background(Backdrop())
            .navigationTitle("\(liveEntry.repo)#\(liveEntry.issue)")
            #if os(iOS)
                .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }

    private var headerCard: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                TagBadge(text: liveEntry.stage.label, tone: liveEntry.stage.tone, filled: true)
                if liveEntry.isSpike { TagBadge(text: "spike", tone: .purple) }
                if liveEntry.round > 0 {
                    let cap = model.maxRounds(for: liveEntry.repo)
                    TagBadge(text: cap > 0 ? "round \(liveEntry.round)/\(cap)" : "round \(liveEntry.round)", tone: .neutral)
                }
                Spacer()
                Text("pos #\(liveEntry.position + 1)")
                    .mono(11)
                    .foregroundStyle(look.palette.mute)
            }

            if let title = liveEntry.title, !title.isEmpty {
                Text(title)
                    .ui(17, .semibold, look)
                    .foregroundStyle(look.palette.foreground)
            }

            if let verdict = liveEntry.lastVerdict, !verdict.isEmpty {
                HStack(spacing: 6) {
                    Text("Last verdict:")
                        .mono(11)
                        .foregroundStyle(look.palette.mute)
                    TagBadge(text: verdict, tone: Formatting.verdictTone(verdict))
                }
            }

            if let waiting = liveEntry.waiting, !waiting.isEmpty {
                Text("Waiting: \(waiting)")
                    .mono(12)
                    .foregroundStyle(look.palette.amber)
            }

            HStack(spacing: 12) {
                if let sha = liveEntry.headSha, !sha.isEmpty {
                    Button {
                        Clipboard.copy(sha)
                        model.showToast("Copied SHA \(Formatting.shortSha(sha))", tone: .good)
                    } label: {
                        Label(Formatting.shortSha(sha), systemImage: "doc.on.doc")
                            .mono(11, .semibold)
                            .foregroundStyle(look.palette.mute)
                    }
                    .buttonStyle(.plain)
                }
                if let urlStr = liveEntry.issueUrl, let url = URL(string: urlStr) {
                    Link(destination: url) {
                        Label("Issue", systemImage: "arrow.up.right.square")
                            .mono(11, .semibold)
                            .foregroundStyle(look.palette.link)
                    }
                }
                if let urlStr = liveEntry.prUrl, let url = URL(string: urlStr) {
                    Link(destination: url) {
                        Label("PR #\(liveEntry.prNumber ?? 0)", systemImage: "arrow.up.right.square")
                            .mono(11, .semibold)
                            .foregroundStyle(look.palette.link)
                    }
                }
            }
        }
        .padding(14)
        .panelCard(look, radius: 14)
    }

    private var workflowBar: some View {
        let steps = WorkflowStepper.steps(for: liveEntry)
        return VStack(alignment: .leading, spacing: 8) {
            Text("WORKFLOW")
                .mono(11, .bold)
                .foregroundStyle(look.palette.mute)
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(Array(steps.enumerated()), id: \.element.id) { idx, step in
                        if idx > 0 {
                            Text("→")
                                .mono(11)
                                .foregroundStyle(look.palette.mute)
                        }
                        let tone: Tone = switch step.state {
                        case .done: .good
                        case .active: .warn
                        case .failed: .bad
                        case .todo: .neutral
                        }
                        TagBadge(text: step.label, tone: tone, filled: step.state == .active)
                    }
                }
            }
        }
        .padding(14)
        .panelCard(look, radius: 14)
    }

    private var actionsCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("ACTIONS")
                .mono(11, .bold)
                .foregroundStyle(look.palette.mute)

            HStack(spacing: 8) {
                actionButton("Move to Top", icon: "arrow.up.to.line", tone: .accent) {
                    Task { await model.moveToTop(liveEntry) }
                }
                actionButton(
                    liveEntry.stage == .parked ? "Unpark" : "Park",
                    icon: liveEntry.stage == .parked ? "play.fill" : "pause.fill",
                    tone: .warn
                ) {
                    Task { await model.togglePark(liveEntry) }
                }
            }

            HStack(spacing: 8) {
                if let lane = liveEntry.lane, !lane.isEmpty {
                    actionButton("Lane Logs", icon: "terminal", tone: .cyan) {
                        dismiss()
                        model.jumpToLane(named: lane)
                    }
                }
                actionButton("Remove", icon: "trash", tone: .bad) {
                    Task {
                        await model.removeFromQueue(liveEntry)
                        dismiss()
                    }
                }
            }
        }
        .padding(14)
        .panelCard(look, radius: 14)
    }

    private func actionButton(_ title: String, icon: String, tone: Tone, action: @escaping () -> Void) -> some View {
        let color = tone.color(in: look.palette)
        let shape = RoundedRectangle(cornerRadius: look.radius(10))
        return Button(action: action) {
            Label(title, systemImage: icon)
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(color)
                .frame(maxWidth: .infinity)
                .padding(.vertical, 10)
                .background(color.opacity(0.12), in: shape)
                .overlay(shape.strokeBorder(color.opacity(0.45), lineWidth: 1))
        }
        .buttonStyle(.plain)
    }

    private var blockersCard: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("BLOCKERS")
                .mono(11, .bold)
                .foregroundStyle(look.palette.mute)
            HStack(spacing: 8) {
                TextField("e.g. #49, #50 (empty to clear)", text: $blockersText)
                    .textFieldStyle(.plain)
                    .mono(13)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 8)
                    .background(look.palette.background, in: RoundedRectangle(cornerRadius: look.radius(8)))
                    .overlay(RoundedRectangle(cornerRadius: look.radius(8)).strokeBorder(look.palette.edge, lineWidth: 1))
                Button("Save") {
                    let parsed = Formatting.parseBlockers(blockersText, excluding: liveEntry.issue)
                    Task { await model.setBlockers(liveEntry, blockers: parsed) }
                }
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(look.palette.background)
                .padding(.horizontal, 14)
                .padding(.vertical, 8)
                .background(look.palette.lead, in: RoundedRectangle(cornerRadius: look.radius(8)))
                .buttonStyle(.plain)
            }
        }
        .padding(14)
        .panelCard(look, radius: 14)
    }

    private func prDiffCard(prNumber: UInt64) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("PULL REQUEST #\(prNumber)")
                    .mono(11, .bold)
                    .foregroundStyle(look.palette.mute)
                Spacer()
                Button(showDiff ? "Hide Diff" : "Load Diff") {
                    if showDiff {
                        showDiff = false
                    } else {
                        showDiff = true
                        if prDiffText == nil { loadDiff(prNumber: prNumber) }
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
                } else if let diff = prDiffText {
                    DiffViewer(diffText: diff)
                }
            }
        }
        .padding(14)
        .panelCard(look, radius: 14)
    }

    private func loadDiff(prNumber: UInt64) {
        prLoading = true
        prError = nil
        Task {
            defer { prLoading = false }
            do {
                prDiffText = try await model.fetchPrDiff(repo: liveEntry.repo, number: prNumber)
            } catch {
                prError = error.localizedDescription
            }
        }
    }
}
