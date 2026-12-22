// Queue tab: dashboard stats, quota strip, repo pills, grouped/flat queue rows, and collapsible `done 24h` section.
import DroverFFI
import SwiftUI

internal struct QueueView: View {
    @Environment(\.look) private var look
    let model: BoardModel
    @State private var showDone = true
    @State private var groupEpics = true
    @State private var queuedOnly = false
    @State private var dependencies = false

    internal var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 14) {
                if let stats = model.snapshot.stats {
                    StatsStripView(stats: stats, model: model)
                }

                AskStripView(model: model)

                if let status = model.snapshot.status,
                    status.heavy.max > 0 || !status.accounts.isEmpty
                {
                    HostQuotaStrip(status: status) { model.showLimits = true }
                        .padding(.horizontal, 16)
                }

                if !model.repos.isEmpty {
                    RepoPillBar(model: model)
                }

                filterRow
                    .padding(.horizontal, 16)

                HStack(spacing: Metrics.row) {
                    Toggle("Queued only", isOn: $queuedOnly)
                    Toggle("Epics", isOn: $groupEpics)
                    Toggle("Graph", systemImage: "point.3.connected.trianglepath.dotted", isOn: $dependencies)
                }
                .font(.footnote.weight(.medium)).toggleStyle(.button).tint(look.palette.link)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, Metrics.sheet)

                if dependencies { QueueGraph(model: model).padding(.horizontal, Metrics.sheet) }
                QueuePulls(model: model).padding(.horizontal, Metrics.sheet)

                queueSection
                    .padding(.horizontal, 16)

                doneSection
                    .padding(.horizontal, 16)
            }
            .padding(.bottom, 28)
        }
        .background(Backdrop())
        .refreshable { await model.refresh() }
    }

    private var filterRow: some View {
        HStack(spacing: 8) {
            HStack(spacing: 6) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 13))
                    .foregroundStyle(look.palette.mute)
                TextField("Filter issues, repos, lanes…", text: Binding(
                    get: { model.searchText },
                    set: { model.searchText = $0 }
                ))
                .textFieldStyle(.plain)
                .ui(14, .regular, look)
                if !model.searchText.isEmpty {
                    Button { model.searchText = "" } label: {
                        Image(systemName: "xmark.circle.fill")
                            .foregroundStyle(look.palette.mute)
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 8)
            .panelCard(look, radius: 10)

            Menu {
                Toggle("Group by repository", isOn: Binding(
                    get: { model.preferences.groupByRepo },
                    set: { model.preferences.groupByRepo = $0 }
                ))
            } label: {
                Image(systemName: "slider.horizontal.3")
                    .frame(width: 40, height: 40)
                    .panelCard(look, radius: 10)
            }
            .accessibilityLabel("Queue layout")

            Button { model.showBacklog = true } label: {
                HStack(spacing: 4) {
                    Image(systemName: "tray.full")
                    Text("\(model.backlogIssues.count)")
                        .mono(11, .semibold)
                }
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(look.palette.foreground)
                .padding(.horizontal, 10)
                .frame(height: 36)
                .panelCard(look, radius: 10)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Open backlog")

            Button { model.showNewIssue = true } label: {
                Image(systemName: "plus")
                    .font(.system(size: 14, weight: .bold))
                    .foregroundStyle(look.palette.background)
                    .frame(width: 36, height: 36)
                    .background(look.palette.lead, in: RoundedRectangle(cornerRadius: look.radius(10)))
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Create new issue")
        }
    }

    @ViewBuilder
    private var queueSection: some View {
        let items = model.filteredQueue.filter { !queuedOnly || $0.stage == .queued }
        if items.isEmpty {
            EmptyStateCard(
                icon: "checkmark.circle",
                title: "Queue is clear",
                subtitle: model.selectedRepo.map { "No queued issues in \($0). Open Backlog to enqueue work." }
                    ?? "No active queued issues. Tap Backlog or + to add work."
            )
        } else if model.preferences.groupByRepo {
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

    @ViewBuilder
    private func queueRows(_ entries: [FfiQueueEntry]) -> some View {
        if groupEpics {
            let labels = model.epicNames
            let groups = Dictionary(grouping: entries) { labels["\($0.repo)#\($0.issue)"] ?? "" }
            ForEach(groups.keys.sorted(), id: \.self) { name in
                if name.isEmpty {
                    ForEach(groups[name] ?? []) { QueueRowCard(entry: $0, model: model) }
                } else {
                    QueueEpic(name: name, entries: groups[name] ?? [], model: model)
                }
            }
        } else {
            ForEach(entries) { QueueRowCard(entry: $0, model: model) }
        }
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
                }.font(.subheadline).foregroundStyle(status.paused ? look.palette.green : look.palette.amber)
                    .frame(minHeight: 44)
            }
        }
    }

    private var doneSection: some View {
        let doneItems = model.filteredRecentDone
        return VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Button {
                    withAnimation(.easeInOut(duration: 0.18)) { showDone.toggle() }
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: showDone ? "chevron.down" : "chevron.right")
                            .font(.system(size: 10, weight: .bold))
                        Text("DONE \(model.preferences.doneWindow.label.uppercased()) (\(doneItems.count))")
                            .mono(11, .bold)
                    }
                    .foregroundStyle(look.palette.mute)
                }
                .buttonStyle(.plain)

                Spacer()

                HStack(spacing: 4) {
                    ForEach(DoneWindow.allCases) { window in
                        let active = model.preferences.doneWindow == window
                        Button(window.label) {
                            Task { await model.setDoneWindow(window) }
                        }
                        .font(.system(size: 11, weight: active ? .bold : .medium, design: .monospaced))
                        .foregroundStyle(active ? look.palette.background : look.palette.mute)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 3)
                        .background(
                            active ? look.palette.lead : look.cardFill,
                            in: RoundedRectangle(cornerRadius: look.radius(6))
                        )
                        .buttonStyle(.plain)
                    }
                }
            }
            .padding(.top, 6)

            if showDone {
                if doneItems.isEmpty {
                    Text("No merged issues in the last \(model.preferences.doneWindow.label).")
                        .ui(12, .regular, look)
                        .foregroundStyle(look.palette.mute)
                        .padding(.vertical, 6)
                } else {
                    ForEach(doneItems) { item in
                        HStack(alignment: .top, spacing: 10) {
                            Image(systemName: "checkmark.seal.fill")
                                .font(.system(size: 14))
                                .foregroundStyle(look.palette.green)
                                .padding(.top, 2)
                            VStack(alignment: .leading, spacing: 3) {
                                HStack(spacing: 6) {
                                    Text("\(item.repo)#\(item.issue)")
                                        .mono(12, .semibold)
                                        .foregroundStyle(look.palette.foreground)
                                    if let pr = item.prNumber {
                                        TagBadge(text: "PR #\(pr)", tone: .good)
                                    }
                                    if let sha = item.mergeSha {
                                        Text(Formatting.shortSha(sha))
                                            .mono(11)
                                            .foregroundStyle(look.palette.mute)
                                    }
                                    Spacer()
                                    Text(Formatting.relativeAge(from: item.mergedAt, now: model.referenceNow))
                                        .mono(11)
                                        .foregroundStyle(look.palette.mute)
                                }
                                if let title = item.title, !title.isEmpty {
                                    Text(title)
                                        .ui(13, .regular, look)
                                        .foregroundStyle(look.palette.foreground.opacity(0.88))
                                        .lineLimit(2)
                                }
                            }
                        }
                        .padding(12)
                        .panelCard(look, radius: 12)
                    }
                }
            }
        }
    }
}

/// One queued issue card with stage badge, round counter, PR/lane chips, blockers, and quick context actions.
private struct QueueEpic: View {
    @Environment(\.look) private var look
    let name: String
    let entries: [FfiQueueEntry]
    let model: BoardModel
    @State private var expanded = true
    var body: some View {
        DisclosureGroup(isExpanded: $expanded) {
            ForEach(entries) { QueueRowCard(entry: $0, model: model) }
        } label: {
            Text("\(name) · \(model.epicProgressLabel(name, visible: entries.count))").font(.subheadline.weight(.medium))
                .foregroundStyle(look.palette.purple)
        }
    }
}

struct QueueReasons: View {
    @Environment(\.look) private var look
    let model: BoardModel
    let entry: FfiQueueEntry
    var details = false

    var body: some View {
        let ui = model.presentation(for: entry)
        let known = ui?.pending ?? []
        let unknown = ui?.unknown ?? entry.blockedBy
        VStack(alignment: .leading, spacing: 5) {
            if !known.isEmpty {
                Label("Blocked by " + refs(known), systemImage: "pause.circle").foregroundStyle(look.palette.amber)
            }
            if !unknown.isEmpty {
                Text("Dependencies · " + refs(unknown)).foregroundStyle(look.palette.mute)
            }
            if details, let done = ui?.completed, !done.isEmpty {
                Label("Completed · " + refs(done), systemImage: "checkmark").foregroundStyle(look.palette.green)
            }
            if let text = ui?.waitReason ?? (ui == nil ? entry.waiting : nil), !text.isEmpty {
                Text(verbatim: text).foregroundStyle(look.palette.amber)
            }
            ForEach(model.openAsks.filter { $0.repo == entry.repo && $0.issue == entry.issue }) { ask in
                Label(ask.question, systemImage: "questionmark.circle").foregroundStyle(look.palette.amber)
            }
        }.font(.footnote).fixedSize(horizontal: false, vertical: true)
    }
    private func refs(_ list: [UInt64]) -> String { list.map { "#\($0)" }.joined(separator: ", ") }
}

struct QueueRowCard: View {
    @Environment(\.look) private var look
    let entry: FfiQueueEntry
    let model: BoardModel
    @State private var removing = false

    var body: some View {
        let ui = model.presentation(for: entry)
        let color = ui?.tone.color(look.palette) ?? entry.stage.tone.color(in: look.palette)
        Button { model.selectedQueueItem = entry } label: {
            VStack(alignment: .leading, spacing: 5) {
                HStack(alignment: .top, spacing: 6) {
                    if ui?.checksRunning == true {
                        WorkSignal(model: model, moving: true, showIdleDot: false)
                            .frame(height: 22).foregroundStyle(color)
                    }
                    RowTitle(title: entry.title ?? "Issue #\(entry.issue)", state: entry.prDraft ? "Draft" : entry.stage.label,
                             tone: color, age: Formatting.relativeAge(from: entry.updatedAt, now: model.referenceNow))
                }
                FieldLine {
                    Text("\(entry.repo)#\(entry.issue)").foregroundStyle(look.palette.link)
                    if let pr = entry.prNumber {
                        Label("PR #\(pr)", systemImage: FfiIcon.pull.symbol).foregroundStyle(look.palette.link)
                    }
                    if entry.isSpike { Text("Spike") }
                    if entry.round > 0 { Text("Round \(entry.round)") }
                    if let verdict = entry.lastVerdict {
                        Text(verdict).foregroundStyle(Formatting.verdictTone(verdict).color(in: look.palette))
                    }
                }
                .font(.footnote).foregroundStyle(look.palette.mute)
                QueueReasons(model: model, entry: entry)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .multilineTextAlignment(.leading)
            .padding(.vertical, Metrics.inline)
            .overlay(alignment: .bottom) { Divider().overlay(look.palette.line) }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .contextMenu {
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
