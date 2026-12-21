// Queue tab: dashboard stats, quota strip, repo pills, grouped/flat queue rows, and collapsible `done 24h` section.
import DroverFFI
import SwiftUI

internal struct QueueView: View {
    @Environment(\.look) private var look
    let model: BoardModel
    @State private var showDone = true

    internal var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 14) {
                AskStripView(model: model)

                if let stats = model.snapshot.stats {
                    StatsStripView(stats: stats)
                }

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

            Button {
                model.preferences.groupByRepo.toggle()
            } label: {
                Image(systemName: model.preferences.groupByRepo ? "rectangle.3.group" : "list.bullet")
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(look.palette.foreground)
                    .frame(width: 36, height: 36)
                    .panelCard(look, radius: 10)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(model.preferences.groupByRepo ? "Switch to flat list" : "Group by repository")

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
        let items = model.filteredQueue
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
                    ForEach(grouped[repoName] ?? []) { entry in
                        QueueRowCard(entry: entry, model: model)
                    }
                }
            }
        } else {
            ForEach(items) { entry in
                QueueRowCard(entry: entry, model: model)
            }
        }
    }

    private func repoHeader(repoName: String, count: Int) -> some View {
        let status = model.repoStatus(named: repoName)
        return HStack(spacing: 8) {
            Text(repoName)
                .mono(12, .bold)
                .foregroundStyle(look.palette.foreground)
            Text("(\(count))")
                .mono(11)
                .foregroundStyle(look.palette.mute)
            if let status {
                if status.paused {
                    TagBadge(text: "paused", tone: .warn)
                }
                Text("\(status.inFlight)/\(status.effectiveCap) slots")
                    .mono(10)
                    .foregroundStyle(look.palette.mute)
            }
            Spacer()
            if let status {
                Button(status.paused ? "Resume" : "Pause") {
                    Task { await model.toggleRepoPause(status) }
                }
                .font(.system(size: 11, weight: .semibold, design: .monospaced))
                .foregroundStyle(status.paused ? look.palette.green : look.palette.amber)
                .buttonStyle(.plain)
            }
        }
        .padding(.top, 4)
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
internal struct QueueRowCard: View {
    @Environment(\.look) private var look
    let entry: FfiQueueEntry
    let model: BoardModel

    internal var body: some View {
        Button { model.selectedQueueItem = entry } label: {
            VStack(alignment: .leading, spacing: 7) {
                HStack(spacing: 6) {
                    Text("\(entry.repo)#\(entry.issue)")
                        .mono(12, .bold)
                        .foregroundStyle(look.palette.foreground)
                    TagBadge(text: entry.stage.label, tone: entry.stage.tone)
                    if entry.isSpike {
                        TagBadge(text: "spike", tone: .purple)
                    }
                    if entry.round > 0 {
                        let maxR = model.maxRounds(for: entry.repo)
                        let roundText = maxR > 0 ? "r\(entry.round)/\(maxR)" : "r\(entry.round)"
                        TagBadge(text: roundText, tone: entry.round >= maxR && maxR > 0 ? .bad : .neutral)
                    }
                    Spacer()
                    Text(Formatting.relativeAge(from: entry.updatedAt, now: model.referenceNow))
                        .mono(11)
                        .foregroundStyle(look.palette.mute)
                }

                if let title = entry.title, !title.isEmpty {
                    Text(title)
                        .ui(14, .medium, look)
                        .foregroundStyle(look.palette.foreground)
                        .lineLimit(2)
                        .multilineTextAlignment(.leading)
                }

                HStack(spacing: 6) {
                    if let pr = entry.prNumber {
                        TagBadge(text: "PR #\(pr)", tone: .accent)
                    }
                    if let lane = entry.lane, !lane.isEmpty {
                        TagBadge(text: lane, tone: .cyan)
                    }
                    if !entry.blockedBy.isEmpty {
                        let list = entry.blockedBy.map { "#\($0)" }.joined(separator: ",")
                        TagBadge(text: "blocked \(list)", tone: .warn)
                    }
                    if let verdict = entry.lastVerdict, !verdict.isEmpty {
                        TagBadge(text: verdict, tone: Formatting.verdictTone(verdict))
                    }
                }

                if let waiting = entry.waiting, !waiting.isEmpty {
                    Text(waiting)
                        .mono(11)
                        .foregroundStyle(look.palette.amber)
                        .lineLimit(1)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(13)
            .panelCard(look, radius: 14)
        }
        .buttonStyle(.plain)
        .contextMenu {
            Button("Move to Top", systemImage: "arrow.up.to.line") {
                Task { await model.moveToTop(entry) }
            }
            Button(entry.stage == .parked ? "Unpark" : "Park", systemImage: entry.stage == .parked ? "play" : "pause") {
                Task { await model.togglePark(entry) }
            }
            if let lane = entry.lane {
                Button("Open Lane Logs", systemImage: "terminal") {
                    model.jumpToLane(named: lane)
                }
            }
            Button("Remove from Queue", systemImage: "trash", role: .destructive) {
                Task { await model.removeFromQueue(entry) }
            }
        }
    }
}
