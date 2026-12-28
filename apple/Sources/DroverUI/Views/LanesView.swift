import DroverFFI
import SwiftUI

struct LanesView: View {
    @Environment(\.look) private var look
    @Bindable var model: BoardModel

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: Metrics.row) {
                HStack {
                    RepoPicker(model: model)
                    BoardSearch(model: model, prompt: "Filter lanes or models")
                    Menu {
                        Button("Drive now · \(model.actionScope)", systemImage: "play") {
                            Task { await model.drive(repo: model.selectedRepo) }
                        }
                        Button("Setup", systemImage: "list.clipboard") { model.showSetup = true }
                    } label: {
                        Image(systemName: "ellipsis.circle").frame(width: 44, height: 44)
                    }.accessibilityLabel("Lane actions")
                }.padding(.horizontal, Metrics.sheet)
                HiddenRepos(model: model).padding(.horizontal, Metrics.sheet)
                laneSections
            }
            .padding(.bottom, 28)
        }
        .scrollEdgeEffectStyle(.soft, for: .all)
        .modifier(RowSwipePage())
        .background(Backdrop())
        .refreshable { await model.refresh() }
        .pets(model.lanePictures, from: model)
    }

    @ViewBuilder private var laneSections: some View {
        let lanes = model.filteredLanes
        let groups = Dictionary(grouping: lanes) { lane in
            model.presentation(for: lane)?.section ?? (lane.isLive ? "working" : "recent")
        }
        let tests = model.filteredTests
        if lanes.isEmpty && tests.isEmpty {
            if model.repoView.notice()?.noneActive != true {
                EmptyStateCard(icon: "waveform.path.ecg", title: "No matching lanes",
                               subtitle: "No active or recent lanes match these filters.")
                    .padding(.horizontal, Metrics.sheet)
            }
        } else {
            ForEach(["needs attention", "working"], id: \.self) { laneSection($0, groups[$0] ?? []) }
            section(testingLabel(), tests) { TestRowCard(test: $0, model: model, last: $0.id == tests.last?.id) }
            ForEach(["at the gate", "recent"], id: \.self) { laneSection($0, groups[$0] ?? []) }
        }
    }

    private func laneSection(_ key: String, _ rows: [FfiLaneInfo]) -> some View {
        section(key, rows) { LaneRowCard(lane: $0, model: model, last: $0.id == rows.last?.id) }
    }

    @ViewBuilder
    private func section<Row: Identifiable>(
        _ key: String, _ rows: [Row], @ViewBuilder card: @escaping (Row) -> some View
    ) -> some View {
        if !rows.isEmpty {
            Text("\(key.prefix(1).uppercased())\(key.dropFirst()) · \(rows.count)")
                .font(.subheadline.weight(.medium)).foregroundStyle(look.palette.mute)
                .padding(.horizontal, Metrics.sheet + 14).padding(.top, 6)
                .accessibilityAddTraits(.isHeader)
            LazyVStack(spacing: 0) { ForEach(rows, content: card) }
                .softCard(look)
                .padding(.horizontal, Metrics.sheet)
        }
    }
}

extension FfiTestRow: Identifiable {
    public var id: String { reference }
}

/// One pull request whose check runs. It opens the same issue detail as its Queue row.
struct TestRowCard: View {
    @Environment(\.look) private var look
    @Environment(\.dynamicTypeSize) private var typeSize
    let test: FfiTestRow
    let model: BoardModel
    var last = false

    @ViewBuilder private var facts: some View {
        if let pr = test.pr {
            Label("PR #\(pr)", systemImage: FfiIcon.pull.symbol).foregroundStyle(look.palette.link)
        }
        if let machine = test.machine {
            PlaceBadge(machine).foregroundStyle(look.palette.mute)
        }
    }

    var body: some View {
        let entry = model.queueEntry(for: test)
        let actions = entry.map(model.actions(for:)) ?? []
        Button { model.selectedQueueItem = entry } label: {
            HStack(spacing: Metrics.inline) {
                RowPet(model: model, pet: test.pet)
                HStack(alignment: .top, spacing: Metrics.inline) {
                    VStack(alignment: .leading, spacing: 6) {
                        RowTitle(title: test.title == test.reference ? "" : test.title, reference: test.reference)
                        if typeSize.isAccessibilitySize {
                            FieldLine { facts }.font(.footnote)
                        } else {
                            HStack(spacing: Metrics.inline) { facts }.font(.footnote).lineLimit(1)
                        }
                    }
                    StateEnd(model: model, signal: test.signal, phase: test.phase,
                             age: Formatting.relativeAge(from: test.since, now: model.referenceNow))
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .multilineTextAlignment(.leading)
            .padding(.vertical, Metrics.row)
            .overlay(alignment: .bottom) { if !last { RowRule() } }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .modifier(RowSwipe(actions: actions, model: model))
        .contextMenu { RowActionButtons(actions: actions, model: model) }
    }
}

struct LaneRowCard: View {
    @Environment(\.look) private var look
    let lane: FfiLaneInfo
    let model: BoardModel
    var last = false
    @State private var confirmKill = false

    var body: some View {
        let actions = model.actions(for: lane)
        Button { model.selectedLane = lane } label: {
            LaneHeading(lane: lane, model: model)
                .padding(.vertical, Metrics.row)
                .overlay(alignment: .bottom) { if !last { RowRule() } }
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .modifier(RowSwipe(actions: actions, model: model))
        .contextMenu {
            RowActionButtons(actions: actions, model: model)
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
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.dynamicTypeSize) private var typeSize
    let lane: FfiLaneInfo
    let model: BoardModel
    var expanded = false
    private var row: FfiLaneRow? { model.presentation(for: lane) }

    @ViewBuilder private func fields(_ row: FfiLaneRow, compact: Bool) -> some View {
        let items = row.details.filter { field in
            expanded || (!field.detailOnly
                && (!compact || field.spoken != nil || field.icon != nil || field.tone != .muted))
        }
        if !expanded { StateWord(signal: row.signal).layoutPriority(1) }
        ForEach(Array(items.enumerated()), id: \.offset) { _, field in
            Group {
                if let spoken = field.spoken {
                    PlaceBadge(icon: field.icon, label: field.label, spoken: spoken)
                } else {
                    HStack(spacing: 3) {
                        if let icon = field.icon, expanded || !field.agent {
                            Image(systemName: icon.symbol).accessibilityHidden(true)
                        }
                        Text(verbatim: text(of: field)).monospacedDigit()
                    }
                }
            }
            .foregroundStyle(field.tone.color(look.palette))
            .layoutPriority(field.tone == .muted && field.spoken == nil ? 0 : 1)
        }
    }

    private func text(of field: FfiLaneField) -> String {
        expanded ? field.full ?? field.label : field.label
    }

    private var signal: FfiSignal {
        row?.signal ?? FfiSignal(icon: .dot, tone: .muted, label: lane.state, word: lane.state)
    }

    private var tint: Color {
        if let row, row.moving { return row.phase.tone.color(look.palette) }
        return (row?.tone ?? (lane.isLive ? .ok : .muted)).color(look.palette)
    }

    private var age: String {
        lane.since.map { Formatting.relativeAge(from: $0, now: model.referenceNow) } ?? ""
    }

    var body: some View {
        HStack(spacing: Metrics.inline) {
            if !expanded { RowPet(model: model, pet: model.pet(for: lane)) }
            content
        }
        .multilineTextAlignment(.leading)
    }

    private var content: some View {
        HStack(alignment: .top, spacing: Metrics.inline) {
            if expanded {
                WorkSignal(model: model, moving: row?.moving == true, style: row?.phase)
                    .foregroundStyle(tint).frame(width: 14, height: 21)
            }
            VStack(alignment: .leading, spacing: 6) {
                RowTitle(title: row?.title ?? lane.name, state: expanded ? row?.state ?? lane.state : "", tone: tint,
                         age: expanded ? age : "", expanded: expanded, reference: row?.reference ?? "")
                if let row {
                    if !expanded && sizeClass == .compact && !typeSize.isAccessibilitySize {
                        HStack(spacing: Metrics.inline) { fields(row, compact: true) }
                            .font(.footnote).lineLimit(1)
                    } else {
                        FieldLine { fields(row, compact: false) }.font(.footnote)
                    }
                    if let reason = row.reason {
                        Label(reason, systemImage: "exclamationmark.circle")
                            .foregroundStyle(row.tone.color(look.palette)).font(.footnote)
                            .lineLimit(expanded ? nil : 1)
                    }
                } else {
                    // Offline previews predate presentation records.
                    Text([expanded ? nil : lane.state, lane.role, lane.account, laneModel(lane: lane).map(text(of:)), lane.effort].compactMap { $0 }.joined(separator: " · "))
                        .font(.footnote).foregroundStyle(look.palette.mute)
                }
            }.frame(maxWidth: .infinity, alignment: .leading)
            if !expanded {
                StateEnd(model: model, signal: signal, phase: row?.moving == true ? row?.phase : nil, age: age)
            }
        }
    }
}
