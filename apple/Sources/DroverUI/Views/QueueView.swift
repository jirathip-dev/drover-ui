// Queue tab: dashboard stats, quota strip, repo pills, grouped/flat queue rows, and collapsible `done 24h` section.
import DroverFFI
import SwiftUI

internal struct QueueView: View {
    @Environment(\.look) private var look
    let model: BoardModel
    @State private var showDone = true
    @State private var groupEpics = false
    @State private var dependencies = false

    internal var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 14) {
                AskStripView(model: model)

                if let stats = model.snapshot.stats {
                    StatsStripView(stats: stats, liveLanes: model.liveLaneCount)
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

                ForEach(model.repos.filter { model.selectedRepo == nil || model.selectedRepo == $0.name }) { repo in
                    if !repo.externalPrs.isEmpty {
                        DisclosureGroup("Untracked PRs · \(repo.name) (\(repo.externalPrs.count))") {
                            ForEach(repo.externalPrs, id: \.number) { pr in
                                UntrackedPR(model: model, repo: repo.name, pr: pr)
                            }
                        }
                        .padding(.horizontal, 16)
                    }
                }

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
                Toggle("Group by epic", isOn: $groupEpics)
                Toggle("Dependencies", isOn: $dependencies)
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
        let items = model.filteredQueue
        if dependencies {
            let blocked = items.filter { !$0.blockedBy.isEmpty }
            DisclosureGroup("Dependencies (\(blocked.count))") {
                if blocked.isEmpty { Text("No blockers in this view").font(.caption) }
                ForEach(blocked) { item in
                    Button {
                        model.selectedQueueItem = item
                    } label: {
                        Text("\(item.repo)#\(item.issue) waits for " + item.blockedBy.map { "#\($0)" }.joined(separator: ", "))
                            .font(.subheadline)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
            }
        }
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
                DisclosureGroup(name.isEmpty ? "No epic" : name) {
                    ForEach(groups[name] ?? []) { QueueRowCard(entry: $0, model: model) }
                }
            }
        } else {
            ForEach(entries) { QueueRowCard(entry: $0, model: model) }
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
                Text("\(status.inFlight) in flight")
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
                HStack(alignment: .top) {
                    Text(entry.title ?? "Issue #\(entry.issue)")
                        .font(.subheadline.weight(.medium))
                        .foregroundStyle(look.palette.foreground)
                        .lineLimit(2)
                        .multilineTextAlignment(.leading)
                    Spacer()
                    TagBadge(text: entry.stage.label, tone: entry.stage.tone)
                }
                HStack(spacing: 6) {
                    Text("\(entry.repo)#\(entry.issue)").mono(11, .semibold)
                    if let pr = entry.prNumber { Text("PR #\(pr)").mono(11) }
                    if entry.isSpike { Text("Spike") }
                    if entry.round > 0 { Text("Round \(entry.round)") }
                    Spacer()
                    Text(Formatting.relativeAge(from: entry.updatedAt, now: model.referenceNow))
                }
                .font(.caption)
                .foregroundStyle(look.palette.mute)
                if !entry.blockedBy.isEmpty {
                    Text("Blocked by " + entry.blockedBy.map { "#\($0)" }.joined(separator: ", "))
                        .font(.caption).foregroundStyle(look.palette.amber)
                }
                if let waiting = entry.waiting, !waiting.isEmpty {
                    Text(waiting)
                        .font(.caption)
                        .foregroundStyle(look.palette.amber)
                        .multilineTextAlignment(.leading)
                        .fixedSize(horizontal: false, vertical: true)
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

private struct UntrackedPR: View {
    let model: BoardModel
    let repo: String
    let pr: FfiExternalPrInfo
    @State private var confirm = false

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(pr.title).font(.subheadline.weight(.medium))
            if let url = URL(string: pr.url), ["http", "https"].contains(url.scheme) {
                Link("\(repo) #\(pr.number) \(pr.draft ? "· Draft" : "")", destination: url)
            }
            if let issue = pr.issue {
                let entry = model.snapshot.queue.first { $0.repo == repo && $0.issue == issue }
                let open = model.snapshot.issues.contains { $0.repo == repo && $0.number == issue && $0.state == "open" }
                if entry == nil && !open {
                    Text("No open issue found").font(.caption)
                } else if let reason = entry?.waiting {
                    Text(reason).font(.caption)
                } else if (entry == nil || entry?.stage == .queued) && entry?.blockedBy.isEmpty != false && entry?.lane == nil && entry?.prNumber == nil {
                    Button("Link to queue · #\(issue)") { confirm = true }
                        .confirmationDialog("Link PR #\(pr.number) to \(repo) #\(issue)?", isPresented: $confirm) {
                            Button("Link to queue") {
                                Task { await model.enqueueIssue(repo: repo, issue: issue, fromPr: pr.number) }
                            }
                        }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.vertical, 8)
    }
}
