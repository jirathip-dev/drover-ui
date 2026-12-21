// Live Lane Detail & Log Tail sheet with auto-refresh, line count selector, and Stop/Kill controls.
import DroverFFI
import SwiftUI

internal struct LaneDetailSheet: View {
    @Environment(\.look) private var look
    @Environment(\.dismiss) private var dismiss
    let lane: FfiLaneInfo
    let model: BoardModel

    @State private var tailText = ""
    @State private var lineCount: UInt32 = 140
    @State private var loading = false
    @State private var errorText: String?
    @State private var autoFollow = true
    @State private var confirmKill = false

    private var liveLane: FfiLaneInfo {
        model.snapshot.lanes.first(where: { $0.name == lane.name }) ?? lane
    }

    internal var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                telemetryHeader
                    .padding(14)

                Divider().overlay(look.palette.line)

                logControlsBar
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)

                logBody
            }
            .background(Backdrop())
            .navigationTitle(liveLane.name)
            #if os(iOS)
                .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
            .alert("Kill \(liveLane.name)?", isPresented: $confirmKill) {
                Button("Cancel", role: .cancel) {}
                Button("Kill Lane", role: .destructive) {
                    Task {
                        await model.killLane(liveLane)
                        await fetchTail()
                    }
                }
            } message: {
                Text("This immediately terminates the agent process without waiting for a clean checkpoint.")
            }
            .task(id: "\(lineCount)-\(autoFollow)") {
                await fetchTail()
                guard autoFollow && liveLane.isLive else { return }
                while !Task.isCancelled && autoFollow && liveLane.isLive {
                    try? await Task.sleep(for: .seconds(3))
                    if !Task.isCancelled { await fetchTail() }
                }
            }
        }
    }

    private var telemetryHeader: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                TagBadge(text: liveLane.state, tone: liveLane.isLive ? .good : .neutral, filled: liveLane.isLive)
                if let role = liveLane.role { TagBadge(text: role, tone: .purple) }
                if let modelName = liveLane.model { TagBadge(text: modelName, tone: .cyan) }
                if let account = liveLane.account { TagBadge(text: account, tone: .neutral) }
                Spacer()
            }

            HStack(spacing: 12) {
                if let branch = liveLane.branch {
                    Label(branch, systemImage: "arrow.triangle.branch")
                        .mono(11)
                        .foregroundStyle(look.palette.mute)
                        .lineLimit(1)
                }
                if let tok = liveLane.tokS {
                    Text("\(tok) tok/s").mono(11, .bold).foregroundStyle(look.palette.green)
                }
                if let rss = liveLane.rssBytes {
                    Text(Formatting.formatBytes(rss)).mono(11).foregroundStyle(look.palette.mute)
                }
                if let cpu = liveLane.cpuPct {
                    Text("\(cpu)% CPU").mono(11).foregroundStyle(look.palette.mute)
                }
                Spacer()
            }

            if liveLane.isLive {
                HStack(spacing: 8) {
                    Button {
                        Task {
                            await model.stopLane(liveLane)
                            await fetchTail()
                        }
                    } label: {
                        Label("Stop Gracefully", systemImage: "stop.circle")
                            .font(.system(size: 12, weight: .semibold))
                            .foregroundStyle(look.palette.amber)
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 8)
                            .background(look.palette.amber.opacity(0.14), in: RoundedRectangle(cornerRadius: look.radius(8)))
                    }
                    .buttonStyle(.plain)

                    Button { confirmKill = true } label: {
                        Label("Kill", systemImage: "xmark.octagon")
                            .font(.system(size: 12, weight: .semibold))
                            .foregroundStyle(look.palette.red)
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 8)
                            .background(look.palette.red.opacity(0.14), in: RoundedRectangle(cornerRadius: look.radius(8)))
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        .panelCard(look, radius: 12)
        .padding(0)
    }

    private var logControlsBar: some View {
        HStack(spacing: 10) {
            Picker("Lines", selection: $lineCount) {
                Text("140").tag(UInt32(140))
                Text("300").tag(UInt32(300))
                Text("500").tag(UInt32(500))
            }
            .pickerStyle(.segmented)
            .frame(maxWidth: 180)

            Toggle("Auto", isOn: $autoFollow)
                .toggleStyle(.button)
                .font(.system(size: 11, weight: .semibold, design: .monospaced))
                .tint(look.palette.green)

            Spacer()

            Button {
                Clipboard.copy(tailText)
                model.showToast("Copied lane logs", tone: .good)
            } label: {
                Image(systemName: "doc.on.doc")
                    .font(.system(size: 13))
                    .foregroundStyle(look.palette.link)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Copy lane logs")

            Button { Task { await fetchTail() } } label: {
                Image(systemName: "arrow.clockwise")
                    .font(.system(size: 13))
                    .foregroundStyle(look.palette.foreground)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Refresh lane logs")
        }
    }

    @ViewBuilder
    private var logBody: some View {
        if let errorText {
            VStack(spacing: 8) {
                Text(errorText).ui(13, .regular, look).foregroundStyle(look.palette.red)
                Button("Retry") { Task { await fetchTail() } }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .padding()
        } else if loading && tailText.isEmpty {
            ProgressView("Loading log tail…")
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            ScrollView([.horizontal, .vertical]) {
                LazyVStack(alignment: .leading, spacing: 2) {
                    let lines = tailText.split(separator: "\n", omittingEmptySubsequences: false)
                    ForEach(Array(lines.enumerated()), id: \.offset) { _, sub in
                        let line = String(sub)
                        Text(line.isEmpty ? " " : line)
                            .mono(11, line.hasPrefix("> ") || line.hasPrefix("==>") ? .semibold : .regular)
                            .foregroundStyle(logLineColor(line))
                            .textSelection(.enabled)
                    }
                }
                .padding(12)
            }
            .background(look.palette.card)
        }
    }

    private func logLineColor(_ line: String) -> Color {
        if line.contains("FAIL") || line.lowercased().contains("error:") { return look.palette.red }
        if line.contains("PASS") { return look.palette.green }
        if line.hasPrefix("> ") || line.hasPrefix("==>") { return look.palette.cyan }
        return look.palette.foreground.opacity(0.92)
    }

    private func fetchTail() async {
        loading = true
        defer { loading = false }
        do {
            let res = try await model.fetchLaneTail(name: liveLane.name, lines: lineCount)
            tailText = res.tail
            errorText = nil
        } catch {
            errorText = error.localizedDescription
        }
    }
}
