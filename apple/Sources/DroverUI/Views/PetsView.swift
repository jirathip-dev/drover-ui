import DroverFFI
import SwiftUI

/// Settings > Pets: pick an agent, then its pet.
struct PetsView: View {
    private static let words = BoardModel.petWords
    @Environment(\.look) private var look
    let model: BoardModel
    @State private var picked = ""
    @State private var removing = false
    @State private var asked: String?

    var body: some View {
        let settings = model.petSettings ?? FfiPetSettings(agents: [], shelf: [])
        let card = petAgent(settings: settings, picked: picked)
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                PetNote(text: model.petError, tone: look.palette.red)
                heading(Self.words.agentsTitle)
                PetClock(model: model) { moving in
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 150), spacing: 10)], spacing: 10) {
                        ForEach(Array(settings.agents.enumerated()), id: \.element.agent) { index, agent in
                            agentCard(agent, on: agent.agent == card?.agent, moving: moving, offset: UInt64(index) * 370)
                        }
                    }
                }
                heading(Self.words.shelfTitle)
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 84), spacing: 6, alignment: .top)], spacing: 6) {
                    ForEach(settings.shelf, id: \.id) { pet in tile(pet, card: card) }
                    addTile
                }
                PetNote(text: Self.words.madeByOthers, tone: look.palette.mute)
                if settings.shelf.contains(where: \.removable) {
                    Toggle(Self.words.remove, isOn: $removing).toggleStyle(.button).tint(look.palette.link).disabled(model.petsBusy)
                    if removing { PetNote(text: Self.words.removeHint, tone: look.palette.mute) }
                }
            }
            .padding(16)
        }
        .background(Backdrop())
        .navigationTitle(Self.words.title)
        .pets(Set(settings.agents.map(\.picture) + settings.shelf.map(\.picture)), from: model)
        .confirmationDialog(removal?.question ?? "", isPresented: Binding(get: { removal != nil }, set: { if !$0 { asked = nil } }),
                            titleVisibility: .visible, presenting: asked) { id in
            Button("Remove", role: .destructive) {
                removing = false
                Task { await model.removePet(id) }
            }
            Button("Cancel", role: .cancel) {}
        } message: { _ in
            Text(verbatim: removal?.detail ?? "")
        }
    }

    private var removal: FfiRemoval? {
        guard let asked, let settings = model.petSettings else { return nil }
        return petRemoval(settings: settings, id: asked)
    }

    private func heading(_ text: String) -> some View {
        Text(verbatim: text).ui(15, .semibold, look).foregroundStyle(look.palette.foreground)
            .accessibilityAddTraits(.isHeader)
    }

    private func agentCard(_ agent: FfiAgentPet, on: Bool, moving: Bool, offset: UInt64) -> some View {
        let ink = look.palette.foreground, shape = RoundedRectangle(cornerRadius: 18, style: .continuous)
        return Button { picked = agent.agent } label: {
            VStack(spacing: 4) {
                Portrait(art: model.art(for: agent.picture), act: agent.act, moving: moving, offset: offset, size: 88)
                    .frame(width: 110, height: 102, alignment: .bottom).padding(.bottom, 10)
                Text(verbatim: agent.name).ui(15, .bold, look).foregroundStyle(ink)
                Text(verbatim: agent.pet).ui(12, .regular, look).foregroundStyle(look.palette.mute)
            }
            .padding(.top, 10).padding(.bottom, 12).padding(.horizontal, 12)
            .frame(maxWidth: .infinity)
            .background(on ? ink.opacity(0.07) : .clear, in: shape)
            .overlay { shape.strokeBorder(on ? ink.opacity(0.45) : look.palette.line) }
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    private func tile(_ pet: FfiShelfPet, card: FfiAgentPet?) -> some View {
        let on = !removing && card?.picture.id == pet.id
        return Button {
            if removing {
                asked = pet.id
            } else if let card, !on {
                Task { await model.choosePet(agent: card.agent, pet: pet.id) }
            }
        } label: {
            PetTile(name: pet.name, on: on, away: removing && pet.removable) {
                Portrait(art: model.art(for: pet.picture), act: .reviewing, moving: false, offset: 0, size: 50)
                    .padding(.bottom, 3)
            }
        }
        .buttonStyle(.plain)
        .disabled(model.petsBusy || (removing && !pet.removable))
        .accessibilityLabel(Text(verbatim: removing ? "Remove \(pet.name)" : pet.name))
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    private var addTile: some View {
        NavigationLink {
            AddPetView(model: model)
        } label: {
            PetTile(name: Self.words.add) {
                Text(verbatim: "+").font(.system(size: 24)).frame(width: 56, height: 56)
                    .overlay {
                        RoundedRectangle(cornerRadius: 14, style: .continuous)
                            .strokeBorder(look.palette.mute, style: StrokeStyle(lineWidth: 1, dash: [4, 3]))
                    }
            }
        }
        .buttonStyle(.plain)
        .disabled(removing || model.petsBusy)
    }
}

/// Settings > Pets > Add a pet: a link or a file, then the pet itself, then a yes or a no.
struct AddPetView: View {
    private static let words = BoardModel.petWords
    @Environment(\.look) private var look
    @Environment(\.dismiss) private var dismiss
    let model: BoardModel
    @State private var link = ""
    @State private var picking = false

    var body: some View {
        ScrollView {
            VStack(spacing: 14) {
                PetNote(text: model.petError, tone: look.palette.red)
                if let pet = model.shownPet { offered(pet) } else { ask }
                if model.petsBusy { ProgressView("Waiting for Drover…").ui(12, .regular, look) }
                PetNote(text: Self.words.madeByOthers, tone: look.palette.mute, side: model.shownPet == nil ? .leading : .center)
            }
            .padding(16)
        }
        .background(Backdrop())
        .navigationTitle(Self.words.add)
        .navigationBarBackButtonHidden(held)
        .interactiveDismissDisabled(held)
        .pets(model.shownPet.map { [$0.picture] } ?? [], from: model)
        .onChange(of: held, initial: true) { _, held in model.hasUnsavedEdits = held }
        .onAppear { model.petError = nil }
        .onDisappear {
            model.hasUnsavedEdits = false
            model.petError = nil
            Task { await model.refusePet() }
        }
        .fileImporter(isPresented: $picking, allowedContentTypes: [.zip]) { result in
            switch result {
            case .success(let file): Task { await model.openPet(file: file) }
            case .failure(let error): model.petError = error.localizedDescription
            }
        }
    }

    private var held: Bool { model.shownPet != nil || model.petsBusy }
    private var wanted: String { link.trimmingCharacters(in: .whitespacesAndNewlines) }

    @ViewBuilder private var ask: some View {
        TextField("Link", text: $link, prompt: Text(verbatim: "https://"))
            .textFieldStyle(.roundedBorder)
            .autocorrectionDisabled()
            #if os(iOS)
            .keyboardType(.URL)
            .textInputAutocapitalization(.never)
            #endif
            .onSubmit(send)
        PetNote(text: Self.words.addHint, tone: look.palette.mute)
        HStack(spacing: 10) {
            Button("Get the pet", action: send).buttonStyle(PetButton(main: true)).disabled(wanted.isEmpty)
            Button("Choose a file…") { picking = true }.buttonStyle(PetButton())
        }
        .disabled(model.petsBusy)
    }

    private func send() {
        guard !wanted.isEmpty, !model.petsBusy else { return }
        Task { await model.addPet(link: wanted) }
    }

    private func offered(_ pet: ShownPet) -> some View {
        let words = petOfferText(offer: pet.offer)
        return VStack(spacing: 10) {
            PetClock(model: model) { moving in
                Portrait(art: model.art(for: pet.picture), act: .working, moving: moving, offset: 0, size: 88)
                    .frame(width: 110, height: 112, alignment: .bottom)
            }
            Text(verbatim: pet.offer.name).ui(15, .bold, look).foregroundStyle(look.palette.foreground)
            Text(verbatim: words.detail).ui(13, .regular, look).multilineTextAlignment(.center)
            HStack(spacing: 10) {
                Button(words.accept) { Task { if await model.acceptPet() { dismiss() } } }.buttonStyle(PetButton(main: true))
                Button(words.refuse) { Task { await model.refusePet() } }.buttonStyle(PetButton())
            }
            .disabled(model.petsBusy)
        }
    }
}

private struct PetButton: ButtonStyle {
    @Environment(\.look) private var look
    @Environment(\.isEnabled) private var enabled
    var main = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label.ui(14, .semibold, look)
            .foregroundStyle(main ? look.palette.background : look.palette.foreground)
            .padding(.horizontal, 14).frame(minHeight: 44)
            .background { if main { Capsule().fill(look.palette.lead) } else { Color.clear.lifted(look, radius: 22) } }
            .contentShape(Capsule())
            .opacity(!enabled ? 0.45 : configuration.isPressed ? 0.7 : 1)
    }
}

private struct PetTile<Art: View>: View {
    @Environment(\.look) private var look
    let name: String
    var on = false
    var away = false
    @ViewBuilder let art: Art

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 16, style: .continuous)
        VStack(spacing: 5) {
            art.frame(width: 56, height: 56, alignment: .bottom)
            Text(verbatim: name).ui(12, .regular, look).foregroundStyle(look.palette.foreground).multilineTextAlignment(.center)
        }
        .padding(.top, 8).padding(.bottom, 9).padding(.horizontal, 4)
        .frame(maxWidth: .infinity)
        .background(on ? look.palette.foreground.opacity(0.08) : .clear, in: shape)
        .overlay { if away { shape.strokeBorder(look.palette.red, style: StrokeStyle(lineWidth: 1, dash: [4, 3])) } }
        .contentShape(shape)
    }
}

private struct PetNote: View {
    @Environment(\.look) private var look
    let text: String?
    let tone: Color
    var side = Alignment.leading

    var body: some View {
        if let text {
            Text(verbatim: text).ui(12, .regular, look).foregroundStyle(tone).frame(maxWidth: .infinity, alignment: side)
        }
    }
}

/// Pets move only on a fresh board, and never with Reduce Motion.
private struct PetClock<Content: View>: View {
    @Environment(\.look) private var look
    @Environment(\.accessibilityReduceMotion) private var reduce
    @Environment(\.scenePhase) private var phase
    let model: BoardModel
    @ViewBuilder let content: (Bool) -> Content

    var body: some View {
        TimelineView(.periodic(from: .now, by: 3)) { tick in
            content(model.fresh(at: tick.date) && !reduce && phase == .active && !look.still)
        }
    }
}
