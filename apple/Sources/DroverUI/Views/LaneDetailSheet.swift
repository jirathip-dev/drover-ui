import DroverFFI
import SwiftUI

struct LaneDetailSheet: View {
    @Environment(\.look) private var look
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase
    let lane: FfiLaneInfo
    let model: BoardModel

    private var busy: Bool {
        model.busyIDs.contains("lane-stop:\(lane.name)") || model.busyIDs.contains("lane-kill:\(lane.name)")
    }
    @State private var tailText = ""
    @State private var blocks: [FfiActivityBlock] = []
    @State private var lineCount: UInt32 = 140
    @State private var loading = false
    @State private var errorText: String?
    @State private var autoFollow = true
    @State private var confirmKill = false
    @State private var raw = false
    @State private var userScrolling = false
    @State private var position = ScrollPosition(edge: .bottom)
    @State private var generation = 0
    @State private var reload = 0
    @State private var run: FfiRunBinding

    init(lane: FfiLaneInfo, model: BoardModel) {
        self.lane = lane
        self.model = model
        _run = State(initialValue: runBindLane(lane: lane))
    }

    private var current: FfiLaneInfo? { runCurrent(run: run, lanes: model.snapshot.lanes) }
    private var live: Bool { current.map { $0.isLive && $0.exit == nil } == true }
    private var fetchingKey: String { "\(lineCount)-\(autoFollow)-\(live)-\(phase)-\(reload)" }
    private var palette: Palette { look.palette }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                header
                Divider()
                controls
                Divider()
                if let errorText {
                    Label(errorText, systemImage: "exclamationmark.circle")
                        .font(.footnote).foregroundStyle(palette.red)
                        .padding(.horizontal, Metrics.sheet).padding(.vertical, 6)
                }
                log
                if live { actions }
            }
            .background(Backdrop())
            .onChange(of: model.snapshot.lanes, initial: true) { _, lanes in run = runObserve(run: run, lanes: lanes) }
            .navigationTitle("Lane")
            .interactiveDismissDisabled(busy)
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }.disabled(busy)
                }
            }
            .alert("Kill \(lane.name)?", isPresented: $confirmKill) {
                Button("Cancel", role: .cancel) {}
                Button("Kill lane", role: .destructive) {
                    guard let current, live, !reviewChange() else { return }
                    Task { await model.killLane(current, run: run); reload += 1 }
                }
            } message: {
                Text("This immediately terminates the agent process without waiting for a clean checkpoint.")
            }
            .task(id: fetchingKey) {
                guard phase == .active, current != nil else { return }
                if !autoFollow && !tailText.isEmpty { return }
                await fetchTail()
                while !Task.isCancelled && autoFollow && live {
                    do { try await Task.sleep(for: .seconds(3)) } catch { return }
                    await fetchTail()
                }
            }
        }
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: Metrics.inline) {
            LaneHeading(lane: current ?? lane, model: model, expanded: true)
            let info = current ?? lane
            ScrollView(.horizontal) {
                HStack(spacing: Metrics.inline) {
                    if let branch = info.branch, !branch.isEmpty {
                        Label(branch, systemImage: "arrow.triangle.branch")
                    }
                    Text(verbatim: info.name)
                    if !info.cwd.isEmpty { Text(verbatim: info.cwd) }
                }
                .font(.system(.caption, design: .monospaced))
                .foregroundStyle(palette.mute).textSelection(.enabled)
            }.scrollIndicators(.hidden)
            let actions = model.actions(for: info)
            if !actions.isEmpty {
                HStack(spacing: Metrics.sheet) { RowActionButtons(actions: actions, model: model) }
                    .font(.subheadline.weight(.medium)).frame(minHeight: 44)
            }
            if current == nil {
                Text(runReplaced(run: run, lanes: model.snapshot.lanes) ? "Replaced by a newer run."
                     : "This lane is no longer in the current snapshot.").font(.footnote)
            }
        }.padding(.horizontal, Metrics.sheet).padding(.vertical, Metrics.row)
    }

    private var controls: some View {
        VStack(spacing: 2) {
            Picker("Output", selection: $raw) {
                Text("Activity").tag(false)
                Text("Raw").tag(true)
            }.pickerStyle(.segmented)
            HStack(spacing: 6) {
                Menu("\(lineCount) lines") {
                    ForEach([140, 300, 500], id: \.self) { count in
                        Button("\(count) lines") { lineCount = UInt32(count); autoFollow = true }
                    }
                }
                Spacer()
                Button(autoFollow ? "Following" : "Latest", systemImage: autoFollow ? "pause" : "arrow.down") {
                    autoFollow.toggle()
                    if autoFollow { position.scrollTo(edge: .bottom) }
                }
                Button("Copy raw output", systemImage: "doc.on.doc") {
                    Clipboard.copy(tailText)
                    model.showToast("Copied lane output", tone: .good)
                }.labelStyle(.iconOnly).disabled(tailText.isEmpty).frame(minWidth: 40)
                Button("Refresh output", systemImage: "arrow.clockwise") {
                    if autoFollow { reload += 1 } else { Task { await fetchTail() } }
                }.labelStyle(.iconOnly).disabled(loading || current == nil).frame(minWidth: 40)
            }
            .font(.subheadline).tint(palette.link).frame(minHeight: 44)
        }.padding(.horizontal, Metrics.sheet).padding(.top, Metrics.inline)
    }

    private var log: some View {
        ScrollView {
            Group {
                if tailText.isEmpty {
                    if loading { ProgressView("Loading output…") }
                    else { Text("No output yet").foregroundStyle(palette.mute) }
                } else if raw {
                    ScrollView(.horizontal) {
                        Text(verbatim: tailText)
                            .font(.system(.footnote, design: .monospaced))
                            .fixedSize().textSelection(.enabled)
                    }
                } else { ActivityText(blocks: blocks) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, Metrics.sheet).padding(.vertical, Metrics.row)
        }
        .scrollPosition($position)
        .onScrollPhaseChange { _, next in userScrolling = next == .interacting || next == .decelerating }
        .onScrollGeometryChange(for: CGFloat.self, of: { $0.contentOffset.y }) { before, after in
            if autoFollow && userScrolling && after < before - 0.5 { autoFollow = false }
        }
        .onChange(of: tailText) { if autoFollow { position.scrollTo(edge: .bottom) } }
        .onChange(of: raw) { if autoFollow { position.scrollTo(edge: .bottom) } }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func reviewChange() -> Bool {
        guard let notice = runUnconfirmedNotice(run: run) else { return false }
        run = runAcknowledge(run: run)
        model.showToast(notice, tone: .neutral)
        reload += 1
        return true
    }

    private var actions: some View {
        VStack(spacing: 0) {
            Divider()
            HStack {
                Button("Stop gracefully", systemImage: "stop.circle") {
                    guard let current, live, !reviewChange() else { return }
                    Task { await model.stopLane(current, run: run); reload += 1 }
                }.tint(palette.link)
                Spacer()
                Button("Kill…", systemImage: "xmark.octagon", role: .destructive) { if !reviewChange() { confirmKill = true } }
                    .tint(palette.red)
            }.disabled(!model.fresh(at: .now)).font(.subheadline).frame(minHeight: 48).padding(.horizontal, Metrics.sheet)
        }
    }

    private func fetchTail() async {
        generation += 1
        let request = generation
        loading = true
        defer { if generation == request { loading = false } }
        do {
            let res = try await model.fetchLaneTail(name: lane.name, lines: lineCount)
            guard generation == request, !Task.isCancelled, current != nil else { return }
            if res.tail != tailText {
                let value = res.tail
                let parsed = await Task.detached { activityBlocks(raw: value, lane: true) }.value
                guard generation == request, !Task.isCancelled else { return }
                tailText = value
                blocks = parsed
            }
            errorText = nil
        } catch {
            if generation == request && !Task.isCancelled { errorText = error.localizedDescription }
        }
    }
}
