// Instant Owner Ask cards (`Needs You`) with 1-tap option pills, custom reply, and pinch-to-zoom image lightbox.
import DroverFFI
import SwiftUI

struct RequestsSheet: View {
    @Environment(\.dismiss) private var dismiss
    @Bindable var model: BoardModel
    private var focus: String? {
        model.focusedAskID.flatMap { id in model.openAsks.contains { $0.id == id } ? id : nil }
    }
    private var busy: Bool { model.busyIDs.contains { $0.hasPrefix("ask:") } }

    var body: some View {
        NavigationStack {
            ScrollViewReader { scroll in
                ScrollView {
                    TimelineView(.periodic(from: .now, by: 15)) { tick in
                        let asks = model.openAsks
                        let hidden = asks.filter { model.snoozed($0, at: tick.date) }.count
                        VStack(alignment: .leading, spacing: Metrics.sheet) {
                            if asks.isEmpty { Text("No open requests").foregroundStyle(.secondary) }
                            if hidden > 0 {
                                Button("Show \(hidden) snoozed", systemImage: "clock.arrow.circlepath") { model.showAllRequests() }
                            }
                            ForEach(asks) { ask in
                                AskCardView(ask: ask, model: model, hidden: model.snoozed(ask, at: tick.date))
                                    .id(ask.id)
                            }
                        }.padding(Metrics.sheet)
                    }
                }
                .onChange(of: focus, initial: true) { _, id in
                    if let id { scroll.scrollTo(id, anchor: .top) }
                }
            }
            .background(Backdrop())
            .navigationTitle("Needs you")
            .toolbar { Button("Done") { dismiss() }.disabled(busy) }
            .boardSheet(item: $model.selectedAskImage, model: model) { AskLightboxSheet(selection: $0, model: model) }
        }.interactiveDismissDisabled(busy)
    }
}

/// One actionable Owner Ask card with parsed open questions, collapsible spec, attachments, and reply controls.
internal struct AskCardView: View {
    @Environment(\.look) private var look
    let ask: FfiAskRecord
    let model: BoardModel
    var hidden = false
    private var draft: Binding<String> {
        Binding(get: { model.replyDrafts[ask.id] ?? "" }, set: { model.replyDrafts[ask.id] = $0 })
    }
    @State private var showSpec = false
    @State private var showImages = false
    @State private var replying = false

    private var parsed: ParsedAsk { ParsedAsk.parse(ask.question) }
    private var isBusy: Bool { model.busyIDs.contains("ask:\(ask.id)") }
    private var buttons: [FfiAskButton] { askButtons(ask: ask) }
    private var approval: Bool { askIsApproval(ask: ask) }

    internal var body: some View {
        // Keep the card's state alive while hidden, so a draft is never lost.
        if !hidden { content.onAppear { if !draft.wrappedValue.isEmpty { replying = true } } }
    }

    private var content: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 6) {
                Label("Needs you", systemImage: "exclamationmark.bubble")
                    .foregroundStyle(look.palette.amber)
                    .font(.caption.weight(.semibold))
                Text(ask.issue.map { "\(ask.repo)#\($0)" } ?? ask.repo)
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(look.palette.link)
                if !ask.kind.isEmpty, ask.kind != "question" {
                    Text(ask.kind).font(.caption).foregroundStyle(look.palette.mute)
                }
                Spacer()
                Button { model.snooze(ask) } label: {
                    Image(systemName: "clock").padding(5)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Snooze for 15 minutes")
                .foregroundStyle(look.palette.mute)
                .disabled(isBusy)
                Text(Formatting.relativeAge(from: ask.createdAt, now: model.referenceNow))
                    .font(.caption).monospacedDigit()
                    .foregroundStyle(look.palette.mute)
            }

            ActivityText(parsed.lead)

            if !parsed.openQuestions.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(Array(parsed.openQuestions.enumerated()), id: \.offset) { idx, q in
                        HStack(alignment: .top, spacing: 6) {
                            Text("\(idx + 1).")
                                .mono(12, .semibold)
                                .foregroundStyle(look.palette.amber)
                            ActivityText(q)
                        }
                    }
                }
            }

            if let spec = parsed.spec {
                DisclosureGroup("Spec details", isExpanded: $showSpec) {
                    ActivityText(spec)
                }
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(look.palette.link)
            }

            if !buttons.isEmpty {
                FieldLine {
                    ForEach(Array(buttons.enumerated()), id: \.offset) { idx, option in
                        let primary = idx == 0
                        let shape = RoundedRectangle(cornerRadius: look.radius(10))
                        Button {
                            Task { await model.answerAsk(ask, choice: option.answer) }
                        } label: {
                            Text(option.label)
                                .ui(13, .semibold, look)
                                .foregroundStyle(primary ? look.palette.green : look.palette.foreground)
                                .padding(.horizontal, 12)
                                .padding(.vertical, 8)
                                .background(primary ? look.palette.green.opacity(0.14) : look.palette.background.opacity(0.6), in: shape)
                                .overlay(shape.strokeBorder(primary ? look.palette.green.opacity(0.55) : look.palette.edge, lineWidth: 1))
                        }
                        .buttonStyle(.plain)
                        .disabled(isBusy)
                    }
                    Button(approval ? "Feedback" : "Reply", systemImage: "arrowshape.turn.up.left") { replying.toggle() }
                        .foregroundStyle(look.palette.link)
                        .accessibilityValue(replying ? "Expanded" : "Collapsed")
                }.font(.footnote.weight(.medium))
            }
            if !ask.images.isEmpty {
                Button("\(ask.images.count) attachment\(ask.images.count == 1 ? "" : "s")", systemImage: "paperclip") {
                    showImages.toggle()
                }.font(.footnote).foregroundStyle(look.palette.link)
                    .accessibilityValue(showImages ? "Expanded" : "Collapsed")
                if showImages {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) {
                            ForEach(ask.images, id: \.self) { imageName in
                                AskImageThumb(askID: ask.id, name: imageName, model: model) {
                                    model.selectedAskImage = AskImageSelection(askID: ask.id, name: imageName)
                                }
                            }
                        }
                    }
                }
            }
            if replying || buttons.isEmpty {
                HStack(spacing: 8) {
                    TextField(approval ? "Revision feedback…" : "Custom reply…", text: draft)
                        .textFieldStyle(.plain)
                        .ui(13, .regular, look)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 8)
                        .background(look.palette.background.opacity(0.65), in: RoundedRectangle(cornerRadius: look.radius(10)))
                        .overlay(RoundedRectangle(cornerRadius: look.radius(10)).strokeBorder(look.palette.edge, lineWidth: 1))
                        .onSubmit(sendCustom)
                    Button(action: sendCustom) {
                        Image(systemName: "paperplane.fill")
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(look.palette.background)
                            .frame(width: 34, height: 34)
                            .background(look.palette.lead, in: RoundedRectangle(cornerRadius: look.radius(10)))
                    }
                    .buttonStyle(.plain)
                    .disabled(draft.wrappedValue.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || isBusy)
                    .accessibilityLabel("Send custom reply")
                }
            }
        }
        .padding(.vertical, 5)
        .padding(.leading, Metrics.row)
        .overlay(alignment: .leading) {
            Capsule().fill(look.palette.amber.opacity(0.75)).frame(width: 2)
        }
    }

    private func sendCustom() {
        let choice: String?
        do {
            choice = try askTextAnswer(ask: ask, draft: draft.wrappedValue)
        } catch {
            model.showToast(error.localizedDescription, tone: .warn)
            return
        }
        guard let choice else { return }
        Task { await model.answerAsk(ask, choice: choice) }
    }
}

/// Lazily fetches and renders one ask attachment image via Rust `DroverFfiClient.askImage`.
internal struct AskImageThumb: View {
    @Environment(\.look) private var look
    let askID: String
    let name: String
    let model: BoardModel
    let onTap: () -> Void
    @State private var data: Data?

    internal var body: some View {
        Button(action: onTap) {
            ZStack {
                RoundedRectangle(cornerRadius: look.radius(10))
                    .fill(look.palette.background)
                if let data, let image = platformImage(from: data) {
                    image.resizable().scaledToFill()
                } else {
                    VStack(spacing: 4) {
                        Image(systemName: "photo")
                            .foregroundStyle(look.palette.mute)
                        Text(name)
                            .mono(10)
                            .foregroundStyle(look.palette.mute)
                            .lineLimit(1)
                    }
                    .padding(8)
                }
            }
            .frame(width: 120, height: 84)
            .clipShape(RoundedRectangle(cornerRadius: look.radius(10)))
            .overlay(RoundedRectangle(cornerRadius: look.radius(10)).strokeBorder(look.palette.edge, lineWidth: 1))
        }
        .buttonStyle(.plain)
        .task { data = await model.loadAskImage(askID: askID, name: name) }
    }
}

/// Full-screen pinch-to-zoom lightbox for ask attachment mockups.
internal struct AskLightboxSheet: View {
    @Environment(\.look) private var look
    @Environment(\.dismiss) private var dismiss
    let selection: AskImageSelection
    let model: BoardModel
    @State private var data: Data?
    @State private var zoom: CGFloat = 1.0

    internal var body: some View {
        NavigationStack {
            ZStack {
                Backdrop()
                if let data, let image = platformImage(from: data) {
                    ScrollView([.horizontal, .vertical]) {
                        image
                            .resizable()
                            .scaledToFit()
                            .scaleEffect(zoom)
                            .gesture(
                                MagnificationGesture()
                                    .onChanged { value in zoom = max(1.0, min(value, 4.0)) }
                            )
                            .onTapGesture(count: 2) {
                                withAnimation(.spring(duration: 0.25)) {
                                    zoom = zoom > 1.2 ? 1.0 : 2.5
                                }
                            }
                            .padding()
                    }
                } else {
                    ProgressView("Loading image…")
                        .foregroundStyle(look.palette.mute)
                }
            }
            .navigationTitle(selection.name)
            #if os(iOS)
                .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
            .task { data = await model.loadAskImage(askID: selection.askID, name: selection.name) }
        }
    }
}
