import DroverFFI
import Foundation

/// A pet on show in Add a pet. Without a file, Drover already has it and a no removes it there.
struct ShownPet: Equatable {
    let offer: FfiOffer
    let picture: FfiPicture
    var zip: Data?
}

extension BoardModel {
    nonisolated static let petWords = DroverFFI.petWords()
    private static let petBusy = "pets"

    var petSettings: FfiPetSettings? { snapshot.presentation?.pets }
    var petsBusy: Bool { busyIDs.contains(Self.petBusy) }

    func choosePet(agent: String, pet: String) async {
        await changePets("Pet chosen") { try await $0.choosePet(agent: agent, pet: pet) }
    }

    func removePet(_ id: String) async {
        await changePets("Pet removed") { try await $0.removePet(id: id) }
    }

    /// Drover fetches the link, so the pet is there before anybody saw it.
    func addPet(link: String) async {
        let gen = generation
        await changePets(nil) { service in self.show(try await service.addPetLink(link: link), gen) }
    }

    func openPet(file: URL) async {
        petError = nil
        let gen = generation
        let read = await Task.detached { Self.read(file) }.value
        guard generation == gen, shownPet == nil else { return }
        switch read {
        case .failure(let refusal): petError = refusal.text
        case .success(let read):
            guard let pet = read.pet else {
                await changePets(nil) { self.show(try await $0.addPetFile(id: nil, zip: read.zip), gen) }
                return
            }
            let picture = FfiPicture(id: pet.id, sheet: "file:\(pet.id)")
            keepArt(read.art, for: picture)
            shownPet = ShownPet(offer: FfiOffer(id: pet.id, name: pet.name, inDrover: false), picture: picture, zip: read.zip)
        }
    }

    func acceptPet() async -> Bool {
        guard let pet = shownPet else { return false }
        guard let zip = pet.zip else {
            shownPet = nil
            showToast("Pet added", tone: .good)
            return true
        }
        await changePets("Pet added") { service in
            _ = try await service.addPetFile(id: pet.offer.id, zip: zip)
            self.shownPet = nil
        }
        return shownPet == nil
    }

    /// A no, also when the screen goes away without an answer.
    func refusePet() async {
        guard let pet = shownPet else { return }
        guard pet.zip == nil else {
            shownPet = nil
            return
        }
        await changePets(nil) { service in
            try await service.removePet(id: pet.offer.id)
            self.shownPet = nil
        }
    }

    private func show(_ pet: FfiShelfPet, _ gen: UInt64) {
        guard generation == gen else { return }
        shownPet = ShownPet(offer: FfiOffer(id: pet.id, name: pet.name, inDrover: true), picture: pet.picture)
    }

    private func changePets(_ said: String?, _ work: (any BoardService) async throws -> Void) async {
        guard let captured = service else { return }
        let gen = generation
        petError = nil
        var failed = false
        await performBusy(Self.petBusy, generation: gen) {
            do {
                try await work(captured)
            } catch {
                guard self.isCurrentConnection(captured, generation: gen) else { return }
                self.petError = error.localizedDescription
                failed = true
            }
            guard self.isCurrentConnection(captured, generation: gen) else { return }
            self.applyBoardState(captured.currentState())
            if let said, !failed { self.showToast(said, tone: .good) }
        }
        if generation == gen, failed { await refresh() }
    }

    private struct ReadPet: Sendable {
        let zip: Data
        let pet: FfiPetFile?
        let art: PetArt?
    }

    private struct Refusal: Error { let text: String }

    private nonisolated static func read(_ file: URL) -> Result<ReadPet, Refusal> {
        let scoped = file.startAccessingSecurityScopedResource()
        defer { if scoped { file.stopAccessingSecurityScopedResource() } }
        do {
            let size = try file.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0
            guard size <= petWords.maxBytes else { return .failure(Refusal(text: petWords.tooLarge)) }
            let zip = try Data(contentsOf: file)
            let pet = readPetFile(zip: zip)
            return .success(ReadPet(zip: zip, pet: pet, art: pet.flatMap { PetArt(data: $0.picture) }))
        } catch {
            return .failure(Refusal(text: error.localizedDescription))
        }
    }
}
