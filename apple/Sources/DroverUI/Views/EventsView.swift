// Events tab: chronological fleet logbook with repo/kind filters, search, and `before_seq` pagination.
import DroverFFI
import SwiftUI

internal struct EventsView: View {
    @Environment(\.look) private var look
    let model: BoardModel
    @State private var atEnd = false

    /// Everything that can leave the list short: a new filter, a finished load, reset history or a scroll to the end.
    private struct Fill: Equatable {
        let filter: BoardModel.EventsFilterKey
        let loading: Bool
        let end: FfiEventsEnd
        let shown: Int
        let atEnd: Bool
        let onScreen: Bool
    }

    internal var body: some View {
        let events = model.filteredEvents
        let end = model.eventsEnd
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 12) {
                if !model.eventKinds.isEmpty {
                    kindChips
                }

                HStack(spacing: Metrics.inline) {
                    RepoPicker(model: model)
                    BoardSearch(model: model, prompt: "Search events")
                }.padding(.horizontal, Metrics.sheet)
                HiddenRepos(model: model).padding(.horizontal, Metrics.sheet)

                if !events.isEmpty {
                    let early = events[max(0, events.count - 10)].seq
                    let belowGap = model.eventsGap.flatMap { gap in events.first { $0.seq < gap }?.seq }
                    LazyVStack(spacing: 0) {
                        ForEach(events) { ev in
                            if ev.seq == belowGap { gapRow }
                            EventRowCard(event: ev, model: model, last: ev.id == events.last?.id) {
                                model.selectedEvent = ev
                            }
                            .onAppear { if ev.seq == early { fill(nearEnd: true) } }
                        }
                    }
                    .softCard(look)
                    .padding(.horizontal, 16)
                } else if model.eventsPending {
                    ProgressView("Loading older events…")
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 28)
                } else if model.repoView.notice()?.noneActive != true {
                    EmptyStateCard(
                        icon: "text.alignleft",
                        title: "No matching events",
                        subtitle: "Adjust filters or pull to refresh the logbook."
                    )
                    .padding(.horizontal, 16)
                }

                if model.service != nil {
                    olderEvents(end)
                        .onAppear { atEnd = true }
                        .onDisappear { atEnd = false }
                }
            }
            .padding(.bottom, 28)
        }
        .scrollEdgeEffectStyle(.soft, for: .all)
        .modifier(RowSwipePage())
        .background(Backdrop())
        .refreshable { await model.refresh() }
        .onChange(
            of: Fill(
                filter: model.eventsFilter, loading: model.isLoadingOlderEvents, end: end, shown: events.count,
                atEnd: atEnd, onScreen: model.selectedTab == .events
            ),
            initial: true
        ) { fill(nearEnd: atEnd) }
    }

    private func fill(nearEnd: Bool) {
        guard model.selectedTab == .events else { return }
        Task { await model.loadOlderEventsIfNeeded(nearEnd: nearEnd) }
    }

    /// Stands where newer events made room for older ones, so the rows around it do not read as one unbroken log.
    private var gapRow: some View {
        VStack(spacing: 6) {
            Text("Event limit reached. Some events are missing here.")
                .font(.footnote).foregroundStyle(look.palette.mute)
            Button("Back to newest") { model.restartEvents() }
                .mono(12, .semibold).foregroundStyle(look.palette.link).buttonStyle(.plain)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 12)
        .overlay(alignment: .bottom) { RowRule() }
    }

    private func olderEvents(_ end: FfiEventsEnd) -> some View {
        VStack(spacing: 8) {
            if let note = eventsNote(end: end, now: model.referenceNow) {
                Text(note).font(.footnote).foregroundStyle(look.palette.mute)
            }
            if eventsCanLoad(end: end) {
                Button {
                    Task { await model.loadOlderEvents() }
                } label: {
                    HStack(spacing: 8) {
                        if model.isLoadingOlderEvents { ProgressView().controlSize(.small) }
                        Text(model.isLoadingOlderEvents ? "Loading older events…" : eventsButton(end: end))
                            .mono(12, .semibold)
                    }
                    .foregroundStyle(look.palette.link)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 12)
                    .panelCard(look, radius: 12)
                }
                .buttonStyle(.plain)
                .disabled(model.isLoadingOlderEvents)
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.horizontal, 16)
    }

    private var kindChips: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                kindChip(nil, label: "All")
                ForEach(model.eventKinds, id: \.self) { kind in
                    kindChip(kind, label: kind.replacingOccurrences(of: "-", with: " ").capitalized)
                }
            }
            .padding(.horizontal, 16).padding(.vertical, 6)
        }
        .scrollClipDisabled()
    }

    private func kindChip(_ kind: String?, label: String) -> some View {
        let selected = model.selectedEventKind == kind
        return Button(label) {
            model.selectedEventKind = selected ? nil : kind
            model.haptics.play(.optionChosen)
        }
        .font(.system(size: 11, weight: selected ? .bold : .medium))
        .foregroundStyle(selected ? look.palette.background : look.palette.mute)
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background {
            if selected { RoundedRectangle(cornerRadius: CGFloat(look.soft.controlRadius)).fill(look.palette.lead) }
            else { Color.clear.lifted(look, radius: look.soft.controlRadius) }
        }
        .buttonStyle(.plain)
    }
}

internal struct EventRowCard: View {
    @Environment(\.look) private var look
    let event: FfiEventRecord
    let model: BoardModel
    var last = false
    let onTap: () -> Void

    internal var body: some View {
        let row = eventRow(event: event, issueTitle: model.issueTitle(event.repo, event.issue) ?? "")
        let actions = model.actions(for: event)
        Button(action: onTap) {
            HStack(alignment: .top, spacing: Metrics.inline) {
                VStack(alignment: .leading, spacing: 5) {
                    RowTitle(title: row.title)
                    FieldLine {
                        StateWord(signal: row.signal)
                        if !row.reference.isEmpty { Text(verbatim: row.reference) }
                        if let pr = row.pr {
                            Label("PR #\(pr)", systemImage: FfiIcon.pull.symbol).foregroundStyle(look.palette.link)
                        }
                    }
                    .font(.footnote).foregroundStyle(look.palette.mute)
                }
                StateEnd(model: model, signal: row.signal,
                         age: Formatting.relativeAge(from: event.ts, now: model.referenceNow))
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .multilineTextAlignment(.leading)
            .padding(.vertical, 10)
            .overlay(alignment: .bottom) { if !last { RowRule() } }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .modifier(RowSwipe(actions: actions, model: model))
        .contextMenu { RowActionButtons(actions: actions, model: model) }
    }
}
