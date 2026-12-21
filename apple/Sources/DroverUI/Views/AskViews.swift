// Instant Owner Ask cards (`Needs You`) with 1-tap option pills, custom reply, and pinch-to-zoom image lightbox.
import DroverFFI
import SwiftUI

/// Pinned banner of open Owner Ask cards rendered at the top of the board.
internal struct AskStripView: View {
    @Environment(\.look) private var look
    let model: BoardModel

    internal var body: some View {
        let asks = model.openAsks
        if !asks.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 6) {
                    Image(systemName: "exclamationmark.bubble.fill")
                        .font(.system(size: 12, weight: .bold))
                        .foregroundStyle(look.palette.amber)
                    Text("NEEDS YOU (\(asks.count))")
                        .mono(11, .bold)
                        .foregroundStyle(look.palette.amber)
                    Spacer()
                }
                ForEach(asks) { ask in
                    AskCardView(ask: ask, model: model)
                }
            }
            .padding(.horizontal, 16)
            .padding(.top, 8)
        }
    }
}

/// One actionable Owner Ask card with parsed open questions, collapsible spec, attachments, and reply controls.
internal struct AskCardView: View {
    @Environment(\.look) private var look
    let ask: FfiAskRecord
    let model: BoardModel
    @State private var customReply = ""
    @State private var showSpec = false

    private var parsed: ParsedAsk { ParsedAsk.parse(ask.question) }
    private var isBusy: Bool { model.busyIDs.contains("ask:\(ask.id)") }

    internal var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 6) {
                TagBadge(text: ask.kind.isEmpty ? "ask" : ask.kind, tone: .warn, filled: true)
                Text(ask.issue.map { "\(ask.repo)#\($0)" } ?? ask.repo)
                    .mono(12, .semibold)
                    .foregroundStyle(look.palette.foreground)
                Spacer()
                Text(Formatting.relativeAge(from: ask.createdAt, now: model.referenceNow))
                    .mono(11)
                    .foregroundStyle(look.palette.mute)
            }

            Text(parsed.lead)
                .ui(14, .medium, look)
                .foregroundStyle(look.palette.foreground)
                .fixedSize(horizontal: false, vertical: true)

            if !parsed.openQuestions.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(Array(parsed.openQuestions.enumerated()), id: \.offset) { idx, q in
                        HStack(alignment: .top, spacing: 6) {
                            Text("\(idx + 1).")
                                .mono(12, .semibold)
                                .foregroundStyle(look.palette.amber)
                            Text(q)
                                .ui(13, .regular, look)
                                .foregroundStyle(look.palette.foreground.opacity(0.92))
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
            }

            if let spec = parsed.spec {
                DisclosureGroup("Spec details", isExpanded: $showSpec) {
                    Text(spec)
                        .mono(12)
                        .foregroundStyle(look.palette.mute)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(10)
                        .background(look.palette.background.opacity(0.6), in: RoundedRectangle(cornerRadius: look.radius(8)))
                }
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(look.palette.link)
            }

            if !ask.images.isEmpty {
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

            if !ask.options.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(Array(ask.options.enumerated()), id: \.offset) { idx, option in
                            let primary = idx == 0
                            let shape = RoundedRectangle(cornerRadius: look.radius(10))
                            Button {
                                Task { await model.answerAsk(ask, choice: option) }
                            } label: {
                                Text(option)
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
                    }
                }
            }

            HStack(spacing: 8) {
                TextField("Custom reply…", text: $customReply)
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
                .disabled(customReply.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || isBusy)
                .accessibilityLabel("Send custom reply")
            }
        }
        .padding(14)
        .surface(look, radius: 16)
        .overlay(
            RoundedRectangle(cornerRadius: look.radius(16))
                .strokeBorder(look.palette.amber.opacity(0.5), lineWidth: 1)
        )
    }

    private func sendCustom() {
        let reply = customReply.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !reply.isEmpty else { return }
        customReply = ""
        Task { await model.answerAsk(ask, choice: reply) }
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
