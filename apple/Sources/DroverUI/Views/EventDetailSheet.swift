// Structured Events drawer: verdict badge, error banner, gate pills, inline PR summary/diff, and collapsed Raw JSON.
import DroverFFI
import SwiftUI

internal struct EventDetailSheet: View {
    @Environment(\.look) private var look
    @Environment(\.dismiss) private var dismiss
    let event: FfiEventRecord
    let model: BoardModel

    @State private var showRawJson = false
    @State private var prInfo: FfiHostPr?
    @State private var prDiff: LoadedDiff?
    @State private var loadingDiff = false
    @State private var diffError: String?
    @State private var showDiff = false

    private var parsed: ParsedEventData { ParsedEventData.parse(event.dataJson) }

    internal var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    metaHeader
                    actionBar

                    if let errorText = parsed.error {
                        HStack(alignment: .top, spacing: 8) {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .foregroundStyle(look.palette.red)
                            Text(errorText)
                                .mono(12)
                                .foregroundStyle(look.palette.red)
                                .textSelection(.enabled)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(12)
                        .background(look.palette.red.opacity(0.12), in: RoundedRectangle(cornerRadius: look.radius(10)))
                        .overlay(
                            RoundedRectangle(cornerRadius: look.radius(10))
                                .strokeBorder(look.palette.red.opacity(0.45), lineWidth: 1)
                        )
                    }

                    if let summary = parsed.summary {
                        VStack(alignment: .leading, spacing: 6) {
                            if let verdict = parsed.verdict {
                                TagBadge(text: verdict, tone: parsed.verdictTone, filled: true)
                            }
                            ActivityText(summary)
                                .ui(14, .regular, look)
                                .foregroundStyle(look.palette.foreground)
                                .textSelection(.enabled)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.bottom, Metrics.row)
                        .overlay(alignment: .bottom) { RowRule() }
                    } else if let verdict = parsed.verdict {
                        TagBadge(text: verdict, tone: parsed.verdictTone, filled: true)
                    }

                    if let answer = parsed.answer {
                        VStack(alignment: .leading, spacing: 6) {
                            if let question = parsed.question {
                                ActivityText(question)
                                    .ui(13, .medium, look)
                                    .foregroundStyle(look.palette.mute)
                            }
                            HStack(spacing: 6) {
                                Image(systemName: "checkmark.circle.fill")
                                    .foregroundStyle(look.palette.green)
                                ActivityText(answer)
                                    .ui(14, .semibold, look)
                                    .foregroundStyle(look.palette.foreground)
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(12)
                        .background(look.palette.green.opacity(0.10), in: RoundedRectangle(cornerRadius: look.radius(10)))
                        .overlay(
                            RoundedRectangle(cornerRadius: look.radius(10))
                                .strokeBorder(look.palette.green.opacity(0.45), lineWidth: 1)
                        )
                    }

                    if !parsed.gates.isEmpty {
                        VStack(alignment: .leading, spacing: 8) {
                            Text("Gates")
                                .font(.footnote.weight(.semibold))
                                .foregroundStyle(look.palette.mute)
                            LazyVGrid(columns: [GridItem(.adaptive(minimum: 120), spacing: 6)], alignment: .leading, spacing: 6) {
                                ForEach(parsed.gates) { gate in
                                    TagBadge(text: "\(gate.name): \(gate.status)", tone: gate.tone)
                                }
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.bottom, Metrics.row)
                        .overlay(alignment: .bottom) { RowRule() }
                    }

                    if !parsed.facts.isEmpty {
                        VStack(alignment: .leading, spacing: 8) {
                            Text("Details")
                                .font(.footnote.weight(.semibold))
                                .foregroundStyle(look.palette.mute)
                            ForEach(parsed.facts) { fact in
                                HStack(alignment: .top, spacing: 10) {
                                    Text(fact.key)
                                        .mono(11, .semibold)
                                        .foregroundStyle(look.palette.mute)
                                        .frame(width: 96, alignment: .leading)
                                    Text(fact.value)
                                        .mono(12)
                                        .foregroundStyle(look.palette.foreground)
                                        .textSelection(.enabled)
                                    Spacer(minLength: 0)
                                }
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.bottom, Metrics.row)
                        .overlay(alignment: .bottom) { RowRule() }
                    }

                    if let prNum = parsed.prNumber {
                        prSection(prNum: prNum)
                    }

                    DisclosureGroup("Raw JSON", isExpanded: $showRawJson) {
                        ScrollView(.horizontal) {
                            Text(parsed.prettyJson)
                                .mono(11)
                                .foregroundStyle(look.palette.foreground)
                                .textSelection(.enabled)
                                .padding(10)
                        }
                        .background(look.palette.background, in: RoundedRectangle(cornerRadius: look.radius(8)))
                    }
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(look.palette.mute)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.bottom, Metrics.row)
                    .overlay(alignment: .bottom) { RowRule() }
                }
                .padding(16)
            }
            .background(Backdrop())
            .navigationTitle("Event #\(event.seq)")
            #if os(iOS)
                .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
            .task { await loadPrMetadataIfNeeded() }
        }
    }

    private var metaHeader: some View {
        let signal = eventRow(event: event, issueTitle: "").signal
        return VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Label(signal.label, systemImage: signal.icon.symbol).font(.subheadline.weight(.medium))
                    .foregroundStyle(signal.tone.color(look.palette))
                Text(event.issue.map { "\(event.repo)#\($0)" } ?? event.repo)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(look.palette.link)
                Spacer()
                Text(Formatting.relativeAge(from: event.ts, now: model.referenceNow))
                    .mono(11)
                    .foregroundStyle(look.palette.mute)
            }
            HStack(spacing: Metrics.inline) {
                if !event.actor.isEmpty { Label(event.actor, systemImage: "person") }
                Text(verbatim: event.kind)
            }
            .mono(11)
            .foregroundStyle(look.palette.mute)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.bottom, Metrics.row)
        .overlay(alignment: .bottom) { RowRule() }
    }

    private var actionBar: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                if let sha = parsed.sha {
                    Button {
                        Clipboard.copy(sha)
                        model.showToast("Copied SHA \(Formatting.shortSha(sha))", tone: .good)
                    } label: {
                        Label(Formatting.shortSha(sha), systemImage: "doc.on.doc")
                            .mono(11, .semibold)
                            .foregroundStyle(look.palette.foreground)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 6)
                            .panelCard(look, radius: 8)
                    }
                    .buttonStyle(.plain)
                }

                if let lane = parsed.lane {
                    Button {
                        dismiss()
                        model.jumpToLane(named: lane)
                    } label: {
                        Label("Lane \(lane)", systemImage: "terminal")
                            .mono(11, .semibold)
                            .foregroundStyle(look.palette.link)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 6)
                            .panelCard(look, radius: 8)
                    }
                    .buttonStyle(.plain)
                }

                if let prInfo, let url = model.forgeLink(.pull, repo: event.repo, number: prInfo.number, url: prInfo.url) {
                    Link(destination: url) {
                        Label("Open PR", systemImage: "arrow.up.right.square")
                            .mono(11, .semibold)
                            .foregroundStyle(look.palette.link)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 6)
                            .panelCard(look, radius: 8)
                    }
                }
            }
        }
    }

    private func prSection(prNum: UInt64) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Label("PR #\(prNum)", systemImage: FfiIcon.pull.symbol)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(look.palette.link)
                if let prInfo {
                    TagBadge(text: prInfo.state, tone: prInfo.state == "open" ? .good : .neutral)
                }
                Spacer()
                Button(showDiff ? "Hide Diff" : "View Diff") {
                    if showDiff {
                        showDiff = false
                    } else {
                        showDiff = true
                        if prDiff == nil { loadPrDiff(prNum: prNum) }
                    }
                }
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(look.palette.link)
                .buttonStyle(.plain)
            }

            if let prInfo {
                Text(prInfo.title)
                    .ui(13, .medium, look)
                    .foregroundStyle(look.palette.foreground)
                Text("\(prInfo.headBranch) → \(prInfo.baseBranch)")
                    .mono(11)
                    .foregroundStyle(look.palette.mute)
            }

            if let body = prInfo?.body, !body.isEmpty {
                DisclosureGroup("PR description") { ActivityText(body) }
            }

            if showDiff {
                if loadingDiff {
                    ProgressView("Loading PR diff…").mono(12)
                } else if let diffError {
                    Text(diffError).ui(12, .regular, look).foregroundStyle(look.palette.red)
                } else if let prDiff {
                    DiffViewer(diff: prDiff, link: model.forgeLink(
                        .diff, repo: event.repo, number: prNum, url: prInfo?.url))
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.bottom, Metrics.row)
        .overlay(alignment: .bottom) { RowRule() }
    }

    private func loadPrMetadataIfNeeded() async {
        guard let prNum = parsed.prNumber else { return }
        if let prs = try? await model.fetchRepoPrs(repo: event.repo, open: false) {
            prInfo = prs.first(where: { $0.number == prNum })
        }
    }

    private func loadPrDiff(prNum: UInt64) {
        loadingDiff = true
        diffError = nil
        Task {
            defer { loadingDiff = false }
            do {
                prDiff = await LoadedDiff.parse(try await model.fetchPrDiff(repo: event.repo, number: prNum))
            } catch {
                diffError = error.localizedDescription
            }
        }
    }
}
