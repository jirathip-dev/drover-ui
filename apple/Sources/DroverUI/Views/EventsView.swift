// Events tab: chronological fleet logbook with repo/kind filters, search, and `before_seq` pagination.
import DroverFFI
import SwiftUI

internal struct EventsView: View {
    @Environment(\.look) private var look
    let model: BoardModel

    internal var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 12) {
                AskStripView(model: model)

                if !model.repos.isEmpty {
                    RepoPillBar(model: model)
                }

                if !model.eventKinds.isEmpty {
                    kindChips
                }

                HStack(spacing: 6) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 13))
                        .foregroundStyle(look.palette.mute)
                    TextField("Search events, actors, payloads…", text: Binding(
                        get: { model.searchText },
                        set: { model.searchText = $0 }
                    ))
                    .textFieldStyle(.plain)
                    .ui(14, .regular, look)
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 8)
                .panelCard(look, radius: 10)
                .padding(.horizontal, 16)

                let events = model.filteredEvents
                if events.isEmpty {
                    EmptyStateCard(
                        icon: "text.alignleft",
                        title: "No matching events",
                        subtitle: "Adjust filters, load older events, or pull to refresh the logbook."
                    )
                    .padding(.horizontal, 16)
                } else {
                    ForEach(events) { ev in
                        EventRowCard(event: ev, nowSecs: model.referenceNow) {
                            model.selectedEvent = ev
                        }
                        .padding(.horizontal, 16)
                    }
                }

                if model.service != nil {
                    Button {
                        Task { await model.loadOlderEvents() }
                    } label: {
                        HStack(spacing: 8) {
                            if model.isLoadingOlderEvents { ProgressView().controlSize(.small) }
                            Text(model.isLoadingOlderEvents ? "Loading older…" : "Load older events")
                                .mono(12, .semibold)
                        }
                        .foregroundStyle(look.palette.link)
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 12)
                        .panelCard(look, radius: 12)
                    }
                    .buttonStyle(.plain)
                    .disabled(model.isLoadingOlderEvents)
                    .padding(.horizontal, 16)
                }
            }
            .padding(.bottom, 28)
        }
        .background(Backdrop())
        .refreshable { await model.refresh() }
    }

    private var kindChips: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                kindChip(nil, label: "all kinds")
                ForEach(model.eventKinds, id: \.self) { kind in
                    kindChip(kind, label: kind)
                }
            }
            .padding(.horizontal, 16)
        }
    }

    private func kindChip(_ kind: String?, label: String) -> some View {
        let selected = model.selectedEventKind == kind
        return Button(label) {
            model.selectedEventKind = selected ? nil : kind
        }
        .font(.system(size: 11, weight: selected ? .bold : .medium, design: .monospaced))
        .foregroundStyle(selected ? look.palette.background : look.palette.mute)
        .padding(.horizontal, 9)
        .padding(.vertical, 5)
        .background(selected ? look.palette.lead : look.cardFill, in: RoundedRectangle(cornerRadius: look.radius(10)))
        .buttonStyle(.plain)
    }
}

internal struct EventRowCard: View {
    @Environment(\.look) private var look
    let event: FfiEventRecord
    let nowSecs: Int64
    let onTap: () -> Void

    private var parsed: ParsedEventData { ParsedEventData.parse(event.dataJson) }

    private var kindTone: Tone {
        let k = event.kind.lowercased()
        if k == "merged" || k.contains("pass") { return .good }
        if k.contains("fail") || k.contains("error") || k.contains("kill") { return .bad }
        if k.contains("ask") || k.contains("warn") || k.contains("limit") { return .warn }
        if k.contains("review") { return .purple }
        return .cyan
    }

    internal var body: some View {
        Button(action: onTap) {
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 6) {
                    TagBadge(text: event.kind, tone: kindTone)
                    Text(event.issue.map { "\(event.repo)#\($0)" } ?? event.repo)
                        .mono(12, .semibold)
                        .foregroundStyle(look.palette.foreground)
                    if let verdict = parsed.verdict {
                        TagBadge(text: verdict, tone: parsed.verdictTone)
                    }
                    Spacer()
                    Text(Formatting.relativeAge(from: event.ts, now: nowSecs))
                        .mono(11)
                        .foregroundStyle(look.palette.mute)
                }

                if let line = parsed.error ?? parsed.summary ?? parsed.answer {
                    Text(line)
                        .ui(13, .regular, look)
                        .foregroundStyle(parsed.error != nil ? look.palette.red : look.palette.foreground.opacity(0.9))
                        .lineLimit(2)
                        .multilineTextAlignment(.leading)
                }

                HStack(spacing: 8) {
                    Text("by \(event.actor)")
                        .mono(11)
                        .foregroundStyle(look.palette.mute)
                    if let pr = parsed.prNumber {
                        Text("PR #\(pr)")
                            .mono(11, .semibold)
                            .foregroundStyle(look.palette.link)
                    }
                    if let sha = parsed.sha {
                        Text(Formatting.shortSha(sha))
                            .mono(11)
                            .foregroundStyle(look.palette.mute)
                    }
                    Spacer()
                    Text("#\(event.seq)")
                        .mono(10)
                        .foregroundStyle(look.palette.mute.opacity(0.8))
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(12)
            .panelCard(look, radius: 12)
        }
        .buttonStyle(.plain)
    }
}
