// Limits & Barn sheet: heavy build slots + per-provider Shed accounts with both `5h` and `7d` quota bars & reset timers.
import DroverFFI
import SwiftUI

internal struct LimitsSheet: View {
    @Environment(\.look) private var look
    @Environment(\.dismiss) private var dismiss
    let model: BoardModel
    @State private var setup = false

    internal var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    if let stats = model.snapshot.stats { StatsStripView(stats: stats, model: model) }
                    if let slots = model.snapshot.presentation?.slots, !slots.isEmpty { SlotLine(slots: slots) }
                    Button { setup = true } label: {
                        HStack {
                            Label(model.setupReadiness.headline, systemImage: model.setupReadiness.iconName)
                            Spacer()
                            Image(systemName: "chevron.right")
                        }.font(.subheadline.weight(.medium))
                    }.boardSheet(isPresented: $setup, model: model) { SetupSheet(model: model) }
                    if let status = model.snapshot.status {
                        heavySlotsCard(status.heavy)
                        accountsSection(status.accounts)
                    } else {
                        EmptyStateCard(
                            icon: "gauge.with.dots.needle.33percent",
                            title: "No quota snapshot yet",
                            subtitle: "Connect to a Drover server or refresh to inspect Shed account headroom."
                        )
                    }
                }
                .padding(16)
            }
            .background(Backdrop())
            .navigationTitle("Fleet status")
            #if os(iOS)
                .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button { Task { await model.refresh() } } label: {
                        Image(systemName: "arrow.clockwise")
                    }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }

    private func heavySlotsCard(_ heavy: FfiHeavySlots) -> some View {
        let ratio = heavy.max > 0 ? min(1.0, Double(heavy.active) / Double(heavy.max)) : 0
        let tone: Tone = heavy.max > 0 && heavy.active >= heavy.max ? .accent : .neutral
        return VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("Heavy build slots")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(look.palette.mute)
                Spacer()
                Text("\(heavy.active) / \(heavy.max)")
                    .mono(13, .bold)
                    .foregroundStyle(tone.color(in: look.palette))
            }

            QuotaBar(usedFraction: ratio, paceLeftFraction: nil, tone: tone)

            if heavy.holders.isEmpty {
                Text("No lanes currently holding a heavy build slot.")
                    .ui(12, .regular, look)
                    .foregroundStyle(look.palette.mute)
            } else {
                ForEach(heavy.holders) { holder in
                    HStack(spacing: 6) {
                        TagBadge(text: holder.role, tone: .neutral)
                        Text(holder.issue.map { "\(holder.repo)#\($0)" } ?? holder.repo)
                            .mono(12, .semibold)
                            .foregroundStyle(look.palette.foreground)
                        Spacer()
                        Text(holder.lane)
                            .mono(11)
                            .foregroundStyle(look.palette.mute)
                    }
                }
            }
        }
        .padding(14)
        .panelCard(look, radius: 14)
    }

    @ViewBuilder
    private func accountsSection(_ groups: [FfiAccountSummary]) -> some View {
        if groups.isEmpty {
            EmptyStateCard(
                icon: "person.2.slash",
                title: "No Shed accounts reported",
                subtitle: "This Drover server did not report provider quota windows."
            )
        } else {
            ForEach(groups) { group in
                VStack(alignment: .leading, spacing: 10) {
                    HStack {
                        Text(group.provider.uppercased())
                            .mono(12, .bold)
                            .foregroundStyle(look.palette.foreground)
                        if let active = group.active, !active.isEmpty {
                            TagBadge(text: "active: \(active)", tone: .good)
                        }
                        Spacer()
                        Text("\(group.accounts.count) acct")
                            .mono(11)
                            .foregroundStyle(look.palette.mute)
                    }
                    .padding(.bottom, 4)
                    .overlay(alignment: .bottom) { RowRule() }

                    ForEach(group.accounts) { account in
                        AccountQuotaRow(
                            account: account,
                            isActive: account.name == group.active,
                            nowSecs: model.referenceNow
                        )
                    }
                }
                .padding(14)
                .panelCard(look, radius: 14)
            }
        }
    }
}

/// Heavy build slots and check slots per machine, worded by the shared client.
struct SlotLine: View {
    @Environment(\.look) private var look
    let slots: [FfiSlotCount]

    var body: some View {
        FieldLine(spacing: Metrics.row) {
            ForEach(Array(slots.enumerated()), id: \.offset) { _, slot in
                Text(verbatim: slot.label).monospacedDigit().foregroundStyle(slot.tone.color(look.palette))
            }
        }.font(.footnote.weight(.medium))
    }
}

internal struct AccountQuotaRow: View {
    @Environment(\.look) private var look
    let account: FfiAccountInfo
    let isActive: Bool
    let nowSecs: Int64

    internal var body: some View {
        let overallTone = Formatting.quotaTone(leftPct: account.leftPct)
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Text(account.name)
                    .mono(13, .bold)
                    .foregroundStyle(look.palette.foreground)
                if isActive {
                    TagBadge(text: "active", tone: .good, filled: true)
                }
                if account.ending {
                    TagBadge(text: "ending", tone: .neutral)
                }
                if account.limitedUntil != nil || account.state.lowercased().contains("limit") {
                    TagBadge(text: "limited", tone: .bad)
                }
                Spacer()
                if account.runs > 0 {
                    Text("\(account.runs) runs")
                        .mono(11)
                        .foregroundStyle(look.palette.mute)
                }
                if let left = account.leftPct {
                    Text("\(left)% left")
                        .mono(12, .bold)
                        .foregroundStyle(overallTone.color(in: look.palette))
                }
            }

            if account.windows.isEmpty, let maxUsed = account.maxUsedPct {
                let left = 100 - min(100, maxUsed)
                QuotaBar(
                    usedFraction: Double(min(100, maxUsed)) / 100.0,
                    paceLeftFraction: nil,
                    tone: Formatting.quotaTone(leftPct: left)
                )
            } else {
                ForEach(account.windows) { window in
                    let used = min(100, window.usedPct)
                    let left = 100 - used
                    let tone = Formatting.quotaTone(leftPct: left)
                    VStack(alignment: .leading, spacing: 4) {
                        HStack(spacing: 8) {
                            Text(window.label)
                                .font(.footnote.weight(.semibold))
                                .foregroundStyle(look.palette.foreground)
                                .frame(minWidth: 28, alignment: .leading)
                            if let countdown = Formatting.resetCountdown(resetsAt: window.resetsAt, now: nowSecs) {
                                Text("resets \(countdown)")
                                    .mono(11)
                                    .foregroundStyle(look.palette.mute)
                            }
                            Spacer()
                            Text("\(left)% left (\(used)% used)")
                                .mono(11, .semibold)
                                .foregroundStyle(tone.color(in: look.palette))
                        }
                        QuotaBar(
                            usedFraction: Double(used) / 100.0,
                            paceLeftFraction: Formatting.paceLeftFraction(window: window, now: nowSecs),
                            tone: tone
                        )
                    }
                }
            }
        }
        .padding(.vertical, 4)
    }
}

/// Terminal-style 10-tick quota bar showing remaining/used fill and optional pace tick marker.
internal struct QuotaBar: View {
    @Environment(\.look) private var look
    let usedFraction: Double
    let paceLeftFraction: Double?
    let tone: Tone

    internal var body: some View {
        let clampedUsed = max(0, min(1, usedFraction))
        let remaining = max(0, 1 - clampedUsed)
        GeometryReader { geo in
            let width = geo.size.width
            ZStack(alignment: .leading) {
                RoundedRectangle(cornerRadius: look.radius(3))
                    .fill(look.palette.background)
                    .overlay(
                        RoundedRectangle(cornerRadius: look.radius(3))
                            .strokeBorder(look.palette.edge, lineWidth: 1)
                    )

                RoundedRectangle(cornerRadius: look.radius(2))
                    .fill(tone.color(in: look.palette))
                    .frame(width: max(0, width * remaining))

                if let pace = paceLeftFraction {
                    Rectangle()
                        .fill(look.palette.foreground.opacity(0.85))
                        .frame(width: 2)
                        .offset(x: max(0, min(width - 2, width * pace)))
                }
            }
        }
        .frame(height: 9)
    }
}
