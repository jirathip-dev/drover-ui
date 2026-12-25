import DroverFFI
import SwiftUI

internal struct QueueView: View {
    @Environment(\.look) private var look
    let model: BoardModel
    @State private var showDone = false
    @State private var groupEpics = false
    @State private var queuedOnly = false
    @State private var allGraph = false
    @State private var repoGraph = true

    private var graph: Binding<Bool> { model.selectedRepo == nil ? $allGraph : $repoGraph }

    internal var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 14) {
                filterRow.padding(.horizontal, Metrics.sheet)
                HiddenRepos(model: model).padding(.horizontal, Metrics.sheet)
                queueSection.padding(.horizontal, Metrics.sheet)
                if !queuedOnly {
                    QueuePulls(model: model).padding(.horizontal, Metrics.sheet)
                    doneSection.padding(.horizontal, Metrics.sheet)
                }
            }
            .padding(.bottom, 28)
        }
        .scrollEdgeEffectStyle(.soft, for: .all)
        .modifier(RowSwipePage())
        .background(Backdrop())
        .refreshable { await model.refresh() }
        .pets(model.queuePictures, from: model)
    }

    @ScaledMetric(relativeTo: .subheadline) private var singleRowWidth: CGFloat = 650

    private var filterRow: some View {
        ViewThatFits(in: .horizontal) {
            controls(compact: false).frame(minWidth: singleRowWidth)
            controls(compact: true)
        }
    }

    private func controls(compact: Bool) -> some View {
        VStack(spacing: 6) {
            HStack(spacing: compact ? 4 : Metrics.row) {
                RepoPicker(model: model).frame(maxWidth: compact ? nil : 180, alignment: .leading).layoutPriority(1)
                if compact { Spacer(minLength: 0) }
                if !compact { BoardSearch(model: model, prompt: "Filter issues, repos or labels") }
                Toggle(isOn: graph) {
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: 4) {
                            Image(systemName: FfiIcon.graph.symbol)
                            Text("Graph")
                        }.fixedSize()
                        Image(systemName: FfiIcon.graph.symbol)
                    }
                }
                .toggleStyle(.button).tint(look.palette.link)
                .frame(minWidth: 44, minHeight: 44).lifted(look, radius: look.soft.controlRadius).accessibilityLabel("Graph")
                viewMenu
                Button { model.showJobs = true } label: {
                    if compact { Text("Jobs").frame(minWidth: 44, minHeight: 44) }
                    else { Label("Jobs", systemImage: FfiIcon.jobs.symbol).padding(.horizontal, 12).frame(minHeight: 44) }
                }.buttonStyle(.plain).lifted(look, radius: look.soft.controlRadius)
                Button { model.showNewIssue = true } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "plus").fontWeight(.bold)
                        if !compact { Text("Issue") }
                    }
                    .foregroundStyle(look.palette.background)
                    .padding(.horizontal, compact ? 0 : 10).frame(minWidth: 44, minHeight: 44)
                    .background(look.palette.foreground, in: .rect(cornerRadius: CGFloat(look.soft.controlRadius)))
                }.buttonStyle(.plain).accessibilityLabel("New issue")
            }
            .font(.subheadline.weight(.medium)).lineLimit(1)
            if compact { BoardSearch(model: model, prompt: "Filter issues, repos or labels") }
        }
    }

    private var viewMenu: some View {
        let active = queuedOnly || groupEpics || model.preferences.groupByRepo
        return Menu {
            Toggle("Queued only", isOn: $queuedOnly)
            Toggle("Group by epic", isOn: $groupEpics)
            Toggle("Group by repository", isOn: Binding(
                get: { model.preferences.groupByRepo },
                set: { model.preferences.groupByRepo = $0 }
            ))
            Divider()
            Button("Backlog · \(model.backlogIssues.count)", systemImage: FfiIcon.inbox.symbol) { model.showBacklog = true }
            if let name = model.selectedRepo, let repo = model.repoStatus(named: name) {
                Button(repo.paused ? "Resume \(name)" : "Pause \(name)") { Task { await model.toggleRepoPause(repo) } }
            }
            Button("Drive now · \(model.actionScope)", systemImage: "play") { Task { await model.drive(repo: model.selectedRepo) } }
        } label: {
            Image(systemName: "slider.horizontal.3")
                .frame(width: 44, height: 44)
                .foregroundStyle(active ? look.palette.link : look.palette.foreground)
                .overlay(alignment: .topTrailing) {
                    if active { Circle().fill(look.palette.link).frame(width: 6, height: 6).padding(5) }
                }
        }
        .lifted(look, radius: look.soft.controlRadius)
        .accessibilityLabel(active ? "View options · filtered" : "View options")
    }

    @ViewBuilder
    private var queueSection: some View {
        let items = model.filteredQueue.filter { entry in
            guard entry.stage != .merged && entry.stage != .closed else { return false }
            return !queuedOnly || !(model.presentation(for: entry)?.inProgress ?? (entry.stage != .queued))
        }
        if items.isEmpty {
            if model.repoView.notice()?.noneActive != true {
                EmptyStateCard(
                    icon: "checkmark.circle",
                    title: "Queue is clear",
                    subtitle: model.selectedRepo.map { "No queued issues in \($0). Open View → Backlog to enqueue work." }
                        ?? "No active queued issues. Open View → Backlog or tap + to add work."
                )
            }
        } else if model.preferences.groupByRepo && model.selectedRepo == nil {
            let grouped = Dictionary(grouping: items, by: \.repo)
            let repoNames = grouped.keys.sorted()
            ForEach(repoNames, id: \.self) { repoName in
                VStack(alignment: .leading, spacing: 8) {
                    repoHeader(repoName: repoName, count: grouped[repoName]?.count ?? 0)
                    queueRows(grouped[repoName] ?? [])
                }
            }
        } else {
            queueRows(items)
        }
    }

    private func queueRows(_ entries: [FfiQueueEntry]) -> some View {
        QueueRows(entries: entries, model: model, groupEpics: groupEpics, graph: graph.wrappedValue)
    }

    private func repoHeader(repoName: String, count: Int) -> some View {
        let status = model.repoStatus(named: repoName)
        let holds = model.snapshot.presentation?.entries.filter { $0.repo == repoName && $0.prWait }.count ?? 0
        return HStack {
            VStack(alignment: .leading, spacing: 3) {
                Label("\(repoName) · \(count)", systemImage: "book.closed")
                    .font(.subheadline.weight(.semibold)).foregroundStyle(look.palette.foreground)
                if let status {
                    Text("\(status.paused ? "Paused · " : "")\(status.inFlight) in flight · \(status.effectiveCap) slots · \(holds) PR waits")
                        .font(.caption).foregroundStyle(look.palette.mute)
                }
            }
            Spacer()
            if let status {
                Button(status.paused ? "Resume" : "Pause") {
                    Task { await model.toggleRepoPause(status) }
                }.font(.subheadline).foregroundStyle(status.paused ? look.palette.green : look.palette.link)
                    .frame(minHeight: 44)
            }
        }
    }

    private var doneSection: some View {
        let items = model.filteredRecentDone
        return VStack(spacing: Metrics.inline) {
            HStack {
                Button {
                    showDone.toggle()
                } label: {
                    Label("Merged · \(items.count)", systemImage: showDone ? "chevron.down" : "chevron.right")
                        .font(.subheadline.weight(.medium)).foregroundStyle(look.palette.mute)
                }.buttonStyle(.plain).frame(minHeight: 44)
                Spacer()
                Picker("Window", selection: Binding(
                    get: { model.preferences.doneWindow },
                    set: { value in
                        model.haptics.play(.optionChosen)
                        showDone = true
                        Task { await model.setDoneWindow(value) }
                    }
                )) {
                    ForEach(DoneWindow.allCases) { Text($0.label).tag($0) }
                }.pickerStyle(.segmented).frame(maxWidth: 164)
            }
            if showDone {
                if items.isEmpty {
                    Text("No merges in the last \(model.preferences.doneWindow.label)").font(.footnote).foregroundStyle(.secondary)
                }
                LazyVStack(spacing: 0) { ForEach(items) { item in
                    MergedRowCard(item: item, model: model, last: item.id == items.last?.id)
                } }.softCard(look)
            }
        }
    }
}

/// One merged issue. Its commit is on the issue detail.
struct MergedRowCard: View {
    @Environment(\.look) private var look
    let item: FfiRecentDone
    let model: BoardModel
    var last = false

    var body: some View {
        let actions = model.actions(for: item)
        Button { model.selectedQueueItem = item.entry } label: {
            HStack(alignment: .top, spacing: Metrics.inline) {
                VStack(alignment: .leading, spacing: 4) {
                    RowTitle(title: item.title ?? "", reference: item.entry.id)
                    if let pr = item.prNumber {
                        Label("PR #\(pr)", systemImage: FfiIcon.pull.symbol)
                            .font(.footnote).foregroundStyle(look.palette.link)
                    }
                }
                StateEnd(model: model, signal: stageSignal(stage: .merged),
                         age: Formatting.relativeAge(from: item.mergedAt, now: model.referenceNow))
            }
            .multilineTextAlignment(.leading)
            .padding(.vertical, 10)
            .overlay(alignment: .bottom) { if !last { RowRule() } }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .modifier(RowSwipe(actions: actions, model: model))
        .contextMenu { RowActionButtons(actions: actions, model: model) }
    }
}

extension FfiRecentDone {
    /// The queue record its issue detail opens with once the issue has left the queue.
    var entry: FfiQueueEntry {
        FfiQueueEntry(
            repo: repo, issue: issue, position: 0, stage: .merged, round: 0, blockedBy: [], lane: nil,
            prNumber: prNumber, prUrl: nil, issueUrl: nil, title: title, headSha: nil, failedHeads: [],
            lastVerdict: nil, waiting: nil, updatedAt: mergedAt, isSpike: false
        )
    }
}

/// The other pull requests that share this issue's check, or the full reason it is checked alone.
struct BundleDetail: View {
    @Environment(\.look) private var look
    let model: BoardModel
    let entry: FfiQueueEntry

    var body: some View {
        let ui = model.presentation(for: entry)
        if let bundle = model.snapshot.presentation?.bundles.first(where: { $0.key == ui?.bundle }) {
            VStack(alignment: .leading, spacing: 5) {
                BundleHeading(model: model, bundle: bundle, shown: bundle.size)
                ForEach(ui?.companions ?? [], id: \.self) { Text(verbatim: $0) }
            }.font(.footnote).fixedSize(horizontal: false, vertical: true)
        }
        if let reason = ui?.aloneReason {
            Text(verbatim: reason).font(.footnote).foregroundStyle(look.palette.mute)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

struct QueueReasons: View {
    @Environment(\.look) private var look
    let model: BoardModel
    let entry: FfiQueueEntry

    var body: some View {
        let ui = model.presentation(for: entry)
        let known = ui?.pending ?? []
        let unknown = ui?.unknown ?? entry.blockedBy
        VStack(alignment: .leading, spacing: 5) {
            if !known.isEmpty {
                Label("Blocked by " + refs(known), systemImage: "pause.circle").foregroundStyle(look.palette.mute)
            }
            if !unknown.isEmpty {
                Text("Dependencies · " + refs(unknown)).foregroundStyle(look.palette.mute)
            }
            if let done = ui?.completed, !done.isEmpty {
                Label("Completed · " + refs(done), systemImage: "checkmark").foregroundStyle(look.palette.green)
            }
            if let text = ui?.waitReason ?? (ui == nil ? entry.waiting : nil), !text.isEmpty {
                Text(verbatim: text).foregroundStyle(look.palette.mute)
            }
            ForEach(model.openAsks.filter { $0.repo == entry.repo && $0.issue == entry.issue }) { ask in
                ActivityText(ask.question)
            }
        }.font(.footnote).fixedSize(horizontal: false, vertical: true)
    }
    private func refs(_ list: [UInt64]) -> String { list.map { "#\($0)" }.joined(separator: ", ") }
}

struct QueueRowCard: View {
    @Environment(\.look) private var look
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.horizontalSizeClass) private var sizeClass
    @ScaledMetric(relativeTo: .caption) private var rankWidth: CGFloat = 23
    let entry: FfiQueueEntry
    let model: BoardModel
    var last = false
    @State private var removing = false

    @ViewBuilder private func facts(_ status: FfiQueueStatus?, signal: FfiSignal) -> some View {
        StateWord(signal: signal)
        if let pr = entry.prNumber {
            Label("PR #\(pr)", systemImage: FfiIcon.pull.symbol).foregroundStyle(look.palette.link)
        }
        if let machine = status?.machine {
            PlaceBadge(machine).foregroundStyle(look.palette.mute)
        }
        if let reason = status?.reason {
            Text(verbatim: reason).foregroundStyle(status?.reasonTone.color(look.palette) ?? look.palette.mute)
                .layoutPriority(-1)
        }
    }

    private func rank(_ ui: FfiQueueRow?) -> String {
        (model.selectedRepo == nil ? ui?.rank : ui?.repoRank).map { "\($0)" } ?? ""
    }

    private func age(_ ui: FfiQueueRow?) -> String {
        if ui?.checksRunning == true, let since = ui?.rowStatus.started, model.fresh(at: .now) {
            return Formatting.relativeAge(from: since, now: model.referenceNow)
        }
        return Formatting.relativeAge(from: entry.updatedAt, now: model.referenceNow)
    }

    var body: some View {
        let ui = model.presentation(for: entry)
        let status = ui?.rowStatus
        let signal = status?.signal ?? stageSignal(stage: entry.stage)
        let title = entry.title ?? model.snapshot.issues.first { $0.repo == entry.repo && $0.number == entry.issue }?.title ?? ""
        let actions = model.actions(for: entry)
        return Button { model.selectedQueueItem = entry } label: {
            HStack(spacing: Metrics.inline) {
                if sizeClass != .compact {
                    Text(rank(ui)).font(.caption.monospacedDigit()).foregroundStyle(look.palette.mute)
                        .fixedSize().frame(minWidth: rankWidth, alignment: .leading)
                }
                RowPet(model: model, pet: model.pet(for: entry))
                HStack(alignment: .top, spacing: Metrics.inline) {
                    VStack(alignment: .leading, spacing: 4) {
                        RowTitle(title: title, reference: entry.id)
                        if typeSize.isAccessibilitySize {
                            FieldLine { facts(status, signal: signal) }.font(.footnote)
                        } else {
                            HStack(spacing: 7) { facts(status, signal: signal) }.font(.footnote).lineLimit(1)
                        }
                        if let note = ui?.aloneNote {
                            Text(verbatim: note).font(.footnote).foregroundStyle(look.palette.mute)
                        }
                    }
                    StateEnd(model: model, signal: signal, phase: status?.moving == true ? status?.phase : nil, age: age(ui))
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .multilineTextAlignment(.leading)
            .padding(.vertical, 10)
            .overlay(alignment: .bottom) { if !last { RowRule() } }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .modifier(RowSwipe(actions: actions, model: model))
        .contextMenu {
            RowActionButtons(actions: actions, model: model)
            Button("Move to top", systemImage: "arrow.up.to.line") { Task { await model.moveToTop(entry) } }
            Button(entry.stage == .parked ? "Unpark" : "Park", systemImage: entry.stage == .parked ? "play" : "pause") {
                Task { await model.togglePark(entry) }
            }
            if let lane = entry.lane {
                Button("Open lane", systemImage: "terminal") { model.jumpToLane(named: lane) }
            }
            Button("Remove from queue…", systemImage: "trash", role: .destructive) { removing = true }
        }
        .confirmationDialog("Remove \(entry.repo)#\(entry.issue) from the queue?", isPresented: $removing, titleVisibility: .visible) {
            Button("Remove from queue", role: .destructive) { Task { await model.removeFromQueue(entry) } }
        }
    }
}
