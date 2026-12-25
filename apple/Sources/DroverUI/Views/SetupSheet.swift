// Setup / Readiness Gaps sheet mirroring Web UI ratchet S3 (`GET /api/v1/setup`).
import DroverFFI
import SwiftUI

internal struct SetupSheet: View {
    @Environment(\.look) private var look
    @Environment(\.dismiss) private var dismiss
    let model: BoardModel
    @State private var requiredOnly = false

    internal var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    if let setup = model.snapshot.setup {
                        HStack {
                            Text("\(model.totalSetupGaps) total gap(s) · \(model.requiredSetupGaps) required")
                                .mono(12)
                                .foregroundStyle(look.palette.mute)
                            Spacer()
                            Toggle("Required only", isOn: $requiredOnly)
                                .toggleStyle(.button)
                                .font(.system(size: 11, weight: .semibold, design: .monospaced))
                                .tint(look.palette.link)
                        }

                        if setup.repos.isEmpty {
                            EmptyStateCard(
                                icon: "shield",
                                title: "No setup scans yet",
                                subtitle: "No repository setup scans have run yet."
                            )
                        } else {
                            ForEach(setup.repos) { repoSetup in
                                repoSetupCard(repoSetup)
                            }
                        }
                    } else {
                        EmptyStateCard(
                            icon: "info.circle",
                            title: "Setup scan unavailable",
                            subtitle: "This Drover build does not report GET /api/v1/setup yet."
                        )
                    }
                }
                .padding(16)
            }
            .background(Backdrop())
            .navigationTitle("Setup & Gaps")
            #if os(iOS)
                .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }

    private func repoSetupCard(_ repo: FfiRepoSetup) -> some View {
        let gaps = requiredOnly ? repo.gaps.filter(\.required) : repo.gaps
        let isUnscanned = repo.scannedAt == nil && repo.gaps.isEmpty
        return VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text(repo.repo)
                    .mono(13, .bold)
                    .foregroundStyle(look.palette.foreground)
                Spacer()
                if isUnscanned {
                    TagBadge(text: "unscanned", tone: .neutral)
                } else if gaps.isEmpty {
                    TagBadge(text: "ready", tone: .good)
                } else {
                    TagBadge(text: "\(gaps.count) gap(s)", tone: gaps.contains(where: \.required) ? .bad : .neutral)
                }
            }

            if isUnscanned {
                Text("No setup scan recorded yet.")
                    .ui(12, .regular, look)
                    .foregroundStyle(look.palette.mute)
            } else if gaps.isEmpty {
                Text("All readiness checks satisfied.")
                    .ui(12, .regular, look)
                    .foregroundStyle(look.palette.green)
            } else {
                ForEach(gaps) { gap in
                    VStack(alignment: .leading, spacing: 4) {
                        HStack(spacing: 6) {
                            TagBadge(text: gap.required ? "required" : "optional", tone: gap.required ? .bad : .neutral)
                            if !gap.feature.isEmpty {
                                TagBadge(text: gap.feature, tone: .neutral)
                            }
                            if !gap.scope.isEmpty {
                                TagBadge(text: gap.scope, tone: .neutral)
                            }
                        }
                        Text(gap.gap)
                            .ui(13, .medium, look)
                            .foregroundStyle(look.palette.foreground)
                        if !gap.fix.isEmpty {
                            HStack(spacing: 6) {
                                Text(gap.fix)
                                    .mono(11)
                                    .foregroundStyle(look.palette.link)
                                    .textSelection(.enabled)
                                Spacer()
                                Button {
                                    Clipboard.copy(gap.fix)
                                    model.showToast("Copied fix command", tone: .good)
                                } label: {
                                    Image(systemName: "doc.on.doc")
                                        .font(.system(size: 11))
                                        .foregroundStyle(look.palette.mute)
                                }
                                .buttonStyle(.plain)
                            }
                        }
                    }
                    .padding(.top, 4)
                }
            }
        }
        .padding(14)
        .panelCard(look, radius: 14)
    }
}
