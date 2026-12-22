import DroverFFI
import SwiftUI

struct LanesView: View {
    @Environment(\.look) private var look
    @Bindable var model: BoardModel

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: Metrics.row) {
                AskStripView(model: model)
                if let status = model.snapshot.status, status.heavy.max > 0 || !status.accounts.isEmpty {
                    HostQuotaStrip(status: status) { model.showLimits = true }
                        .padding(.horizontal, Metrics.sheet)
                }
                if !model.repos.isEmpty { RepoPillBar(model: model) }
                HStack {
                    HStack(spacing: 6) {
                        Image(systemName: "magnifyingglass").foregroundStyle(look.palette.mute)
                        TextField("Filter lanes, models or repos", text: $model.searchText)
                            .textFieldStyle(.plain).autocorrectionDisabled()
                        if !model.searchText.isEmpty {
                            Button("Clear", systemImage: "xmark.circle.fill") { model.searchText = "" }
                                .labelStyle(.iconOnly)
                        }
                    }
                    .font(.subheadline).padding(10)
                    .background(look.palette.card, in: .rect(cornerRadius: 10))
                    Menu {
                        Button("Drive now", systemImage: "play") {
                            Task { await model.drive(repo: model.selectedRepo) }
                        }
                        Button("Setup", systemImage: "list.clipboard") { model.showSetup = true }
                    } label: {
                        Image(systemName: "ellipsis.circle").frame(width: 44, height: 44)
                    }.accessibilityLabel("Lane actions")
                }.padding(.horizontal, Metrics.sheet)
                laneSections
            }
            .padding(.bottom, 28)
        }
        .background(Backdrop())
        .refreshable { await model.refresh() }
    }

    @ViewBuilder private var laneSections: some View {
        let lanes = model.filteredLanes
        let groups = Dictionary(grouping: lanes) { lane in
            model.presentation(for: lane)?.section ?? (lane.isLive ? "working" : "recent")
        }
        if lanes.isEmpty {
            EmptyStateCard(icon: "waveform.path.ecg", title: "No matching lanes",
                           subtitle: "No active or recent lanes match these filters.")
                .padding(.horizontal, Metrics.sheet)
        } else {
            ForEach(["needs attention", "working", "at the gate", "recent"], id: \.self) { key in
                if let rows = groups[key] {
                    Text("\(key.prefix(1).uppercased())\(key.dropFirst()) · \(rows.count)")
                        .font(.subheadline.weight(.medium)).foregroundStyle(look.palette.mute)
                        .padding(.horizontal, Metrics.sheet)
                        .accessibilityAddTraits(.isHeader)
                    ForEach(rows) { lane in
                        LaneRowCard(lane: lane, model: model)
                            .padding(.horizontal, Metrics.sheet)
                    }
                }
            }
        }
    }
}

struct LaneRowCard: View {
    @Environment(\.look) private var look
    let lane: FfiLaneInfo
    let model: BoardModel
    @State private var confirmKill = false

    var body: some View {
        Button { model.selectedLane = lane } label: {
            LaneHeading(lane: lane, model: model)
                .padding(.bottom, Metrics.row)
                .overlay(alignment: .bottom) { Divider().overlay(look.palette.line) }
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .contextMenu {
            Button("View Activity", systemImage: "terminal") { model.selectedLane = lane }
            if lane.isLive {
                Group {
                    Button("Stop gracefully", systemImage: "stop.circle") { Task { await model.stopLane(lane) } }
                    Button("Kill lane…", systemImage: "xmark.octagon", role: .destructive) { confirmKill = true }
                }.disabled(!model.fresh(at: .now))
            }
        }
        .alert("Kill \(lane.name)?", isPresented: $confirmKill) {
            Button("Cancel", role: .cancel) {}
            Button("Kill lane", role: .destructive) {
                Task { await model.killLane(lane) }
            }
        } message: {
            Text("This immediately terminates the agent process.")
        }
    }
}

struct LaneHeading: View {
    @Environment(\.look) private var look
    let lane: FfiLaneInfo
    let model: BoardModel
    var expanded = false
    private var row: FfiLaneRow? { model.presentation(for: lane) }
    private var tint: Color {
        (row?.tone ?? (lane.isLive ? .ok : .muted)).color(look.palette)
    }

    var body: some View {
        HStack(alignment: .top, spacing: Metrics.inline) {
            WorkSignal(model: model, moving: row?.moving == true)
                .foregroundStyle(tint).frame(width: 14, height: 21)
            VStack(alignment: .leading, spacing: 6) {
                RowTitle(title: row?.title ?? lane.name, state: row?.state ?? lane.state, tone: tint,
                         age: lane.since.map { Formatting.relativeAge(from: $0, now: model.referenceNow) } ?? "",
                         expanded: expanded)
                if let row {
                    FieldLine {
                        if !row.reference.isEmpty {
                            Text(row.reference).foregroundStyle(look.palette.link)
                        }
                        ForEach(Array(row.details.enumerated()), id: \.offset) { _, field in
                            HStack(spacing: 3) {
                                if let icon = field.icon {
                                    Image(systemName: icon.symbol).accessibilityHidden(true)
                                }
                                Text(verbatim: field.label).monospacedDigit()
                            }
                            .foregroundStyle(field.tone.color(look.palette))
                        }
                    }
                    .font(.footnote)
                    if let reason = row.reason {
                        Label(reason, systemImage: "exclamationmark.circle")
                            .foregroundStyle(look.palette.amber).font(.footnote)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                } else {
                    // Offline previews predate presentation records.
                    Text([lane.role, lane.account, lane.model, lane.effort].compactMap { $0 }.joined(separator: " · "))
                        .font(.footnote).foregroundStyle(look.palette.mute)
                }
            }.frame(maxWidth: .infinity, alignment: .leading)
        }
        .multilineTextAlignment(.leading)
    }
}
