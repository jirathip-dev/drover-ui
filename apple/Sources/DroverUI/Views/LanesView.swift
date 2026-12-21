// Lanes tab: host/quota strip, live & exited agent lane cards with real-time telemetry and quick actions.
import DroverFFI
import SwiftUI

internal struct LanesView: View {
    @Environment(\.look) private var look
    let model: BoardModel

    internal var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 12) {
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

                let lanes = model.filteredLanes
                if lanes.isEmpty {
                    EmptyStateCard(
                        icon: look.pack.laneIcon,
                        title: "All lanes \(look.pack.idleWord)",
                        subtitle: "No active or recent lanes match your filter."
                    )
                    .padding(.horizontal, 16)
                } else {
                    let live = lanes.filter(\.isLive)
                    let ended = lanes.filter { !$0.isLive }

                    if !live.isEmpty {
                        sectionTitle("\(look.pack.activeWord.uppercased()) (\(live.count))")
                        ForEach(live) { lane in
                            LaneRowCard(lane: lane, model: model)
                                .padding(.horizontal, 16)
                        }
                    }

                    if !ended.isEmpty {
                        sectionTitle("RECENT / EXITED (\(ended.count))")
                        ForEach(ended) { lane in
                            LaneRowCard(lane: lane, model: model)
                                .padding(.horizontal, 16)
                        }
                    }
                }
            }
            .padding(.bottom, 28)
        }
        .background(Backdrop())
        .refreshable { await model.refresh() }
    }

    private func sectionTitle(_ title: String) -> some View {
        Text(title)
            .mono(11, .bold)
            .foregroundStyle(look.palette.mute)
            .padding(.horizontal, 16)
            .padding(.top, 4)
    }
}

internal struct LaneRowCard: View {
    @Environment(\.look) private var look
    let lane: FfiLaneInfo
    let model: BoardModel

    private var stateTone: Tone {
        if lane.isLive { return .good }
        if let exit = lane.exit, exit != 0 { return .bad }
        return .neutral
    }

    internal var body: some View {
        Button { model.selectedLane = lane } label: {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 7) {
                    Circle()
                        .fill(stateTone.color(in: look.palette))
                        .frame(width: 8, height: 8)
                    Text(lane.name)
                        .mono(13, .bold)
                        .foregroundStyle(look.palette.foreground)
                        .lineLimit(1)
                    if let role = lane.role, !role.isEmpty {
                        TagBadge(text: role, tone: .purple)
                    }
                    Spacer()
                    if let since = lane.since {
                        Text(Formatting.relativeAge(from: since, now: model.referenceNow))
                            .mono(11)
                            .foregroundStyle(look.palette.mute)
                    }
                }

                HStack(spacing: 6) {
                    if let repo = lane.repo {
                        let ref = lane.issue.map { "\(repo)#\($0)" } ?? repo
                        TagBadge(text: ref, tone: .accent)
                    }
                    if let pr = lane.prNumber {
                        TagBadge(text: "PR #\(pr)", tone: .good)
                    }
                    if let modelName = lane.model, !modelName.isEmpty {
                        TagBadge(text: modelName, tone: .cyan)
                    }
                    if let effort = lane.effort, !effort.isEmpty {
                        TagBadge(text: effort, tone: .neutral)
                    }
                }

                HStack(spacing: 12) {
                    if let account = lane.account, !account.isEmpty {
                        Label(account, systemImage: "person.crop.circle")
                            .mono(11)
                            .foregroundStyle(look.palette.mute)
                            .lineLimit(1)
                    }
                    if let tok = lane.tokS {
                        Text("\(tok) tok/s")
                            .mono(11, .semibold)
                            .foregroundStyle(look.palette.green)
                    }
                    if let rss = lane.rssBytes {
                        Text(Formatting.formatBytes(rss))
                            .mono(11)
                            .foregroundStyle(look.palette.mute)
                    }
                    if let cpu = lane.cpuPct {
                        Text("\(cpu)% CPU")
                            .mono(11)
                            .foregroundStyle(cpu > 85 ? look.palette.amber : look.palette.mute)
                    }
                    if !lane.isLive, let exit = lane.exit {
                        Text("exit \(exit)")
                            .mono(11, .semibold)
                            .foregroundStyle(exit == 0 ? look.palette.green : look.palette.red)
                    }
                    Spacer()
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(13)
            .panelCard(look, radius: 14)
        }
        .buttonStyle(.plain)
        .contextMenu {
            Button("View Live Logs", systemImage: "terminal") {
                model.selectedLane = lane
            }
            if lane.isLive {
                Button("Stop Lane", systemImage: "stop.circle") {
                    Task { await model.stopLane(lane) }
                }
                Button("Kill Lane", systemImage: "xmark.octagon", role: .destructive) {
                    Task { await model.killLane(lane) }
                }
            }
        }
    }
}
