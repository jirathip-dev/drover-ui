import AppKit
import DroverFFI
@testable import DroverUI
import Foundation
import SwiftUI
import Testing

private func shelfPet(_ id: String, _ name: String, added: Bool = false) -> FfiShelfPet {
    FfiShelfPet(id: id, name: name, picture: FfiPicture(id: id, sheet: nil), removable: added)
}

private func state(claude: FfiShelfPet, revision: UInt64 = 1, added: [FfiShelfPet] = [], old: Bool = false) -> FfiBoardState {
    let codex = shelfPet("bunny", "Bunny")
    let shelf = [shelfPet("horse", "Horse"), shelfPet("sheepdog", "Sheepdog"), shelfPet("drop", "Drop"), codex] + added
    var state = FixtureData.initialState
    state.revision = revision
    state.connection = .live
    state.stale = false
    state.snapshot.presentation = FfiPresentation(
        activeRepos: ["atlas"], summary: [0, 0, 0, 0], blocked: 0, lanes: [], entries: [], graph: [], pulls: [], epics: [],
        slots: [], bundles: [],
        pets: old ? nil : FfiPetSettings(agents: [
            FfiAgentPet(agent: "claude", name: "Claude", pet: claude.name, picture: claude.picture, act: .working),
            FfiAgentPet(agent: "codex", name: "Codex", pet: codex.name, picture: codex.picture, act: .reviewing),
        ], shelf: shelf)
    )
    return state
}

private let horse = shelfPet("horse", "Horse"), fox = shelfPet("fox", "Fox", added: true)

@MainActor private func board(_ start: FfiBoardState = state(claude: horse)) -> (BoardModel, ControlledBoardService) {
    let service = ControlledBoardService(url: "https://fleet.example", state: start)
    return (BoardModel(service: service, credentials: MemoryCredentials(), preferencesStore: MemoryPreferences()), service)
}

private func petFile() throws -> URL {
    let folder = FileManager.default.temporaryDirectory.appending(path: "drover-pet-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    try Data(#"{"id":"fox","displayName":"Fox"}"#.utf8).write(to: folder.appending(path: "pet.json"))
    try builtInPet(id: "bunny").write(to: folder.appending(path: "sheet.png"))
    let zip = Process()
    zip.executableURL = URL(filePath: "/usr/bin/zip")
    zip.currentDirectoryURL = folder
    zip.arguments = ["-q", "fox.zip", "pet.json", "sheet.png"]
    try zip.run()
    zip.waitUntilExit()
    return folder.appending(path: "fox.zip")
}

@Test @MainActor func aChosenPetShowsAtOnce() async {
    let (model, service) = board()
    #expect(model.petSettings?.agents.map(\.pet) == ["Horse", "Bunny"])
    service.setPets { _ in fox }
    service.shownState = state(claude: fox, revision: 2, added: [fox])
    await model.choosePet(agent: "claude", pet: "fox")
    #expect(service.petWrites == ["choose claude fox"])
    #expect(model.petSettings?.agents.map(\.pet) == ["Fox", "Bunny"])
    #expect(model.toast?.text == "Pet chosen")
}

@Test @MainActor func anOldServerHasNoPetsPart() {
    #expect(board(state(claude: horse, old: true)).0.petSettings == nil)
}

@Test @MainActor func aFileIsShownBeforeAnythingIsSent() async throws {
    let (model, service) = board()
    service.setPets { _ in fox }
    let file = try petFile()
    defer { try? FileManager.default.removeItem(at: file.deletingLastPathComponent()) }
    await model.openPet(file: file)
    let shown = try #require(model.shownPet)
    #expect(shown.offer == FfiOffer(id: "fox", name: "Fox", inDrover: false))
    #expect(model.art(for: shown.picture) != nil)
    await model.refusePet()
    #expect(model.shownPet == nil && service.petWrites.isEmpty)

    await model.openPet(file: file)
    #expect(await model.acceptPet())
    #expect(service.petWrites == ["file fox"])
    #expect(model.shownPet == nil && model.toast?.text == "Pet added")
}

@Test @MainActor func aRefusedFileGivesDroversReason() async throws {
    let (model, service) = board()
    service.setPets { _ in throw FfiError.Http(status: 400, message: "the zip must hold exactly 2 files, and holds 1") }
    let folder = try petFile().deletingLastPathComponent(), file = folder.appending(path: "pet.json")
    defer { try? FileManager.default.removeItem(at: folder) }
    await model.openPet(file: file)
    #expect(service.petWrites == ["file -"])
    #expect(model.petError?.contains("the zip must hold exactly 2 files, and holds 1") == true)
    #expect(model.shownPet == nil)
}

@Test @MainActor func aLinkIsKeptOrTakenBack() async {
    let (model, service) = board()
    service.setPets { _ in fox }
    await model.addPet(link: "https://pets.example/fox.zip")
    #expect(model.shownPet?.offer.inDrover == true)
    await model.refusePet()
    #expect(service.petWrites == ["link https://pets.example/fox.zip", "remove fox"])
    #expect(model.shownPet == nil)

    await model.addPet(link: "https://pets.example/fox.zip")
    #expect(await model.acceptPet())
    #expect(service.petWrites.last == "link https://pets.example/fox.zip")
}

@Test @MainActor func aRefusedLinkAndALostConnectionSayWhy() async {
    let (model, service) = board()
    for reason in ["the link did not answer with a file", "The connection was lost."] {
        service.setPets { _ in throw FfiError.Http(status: 400, message: reason) }
        await model.addPet(link: "https://pets.example/none")
        #expect(model.petError?.contains(reason) == true)
        #expect(model.shownPet == nil && !model.petsBusy)
    }
}

@Test @MainActor func removingAPetInUseNamesTheAgentAndFreesIt() async throws {
    let (model, service) = board(state(claude: fox, added: [fox]))
    let settings = try #require(model.petSettings)
    #expect(petRemoval(settings: settings, id: "fox")?.detail.contains("Claude") == true)
    #expect(petRemoval(settings: settings, id: "horse") == nil)
    service.setPets { _ in fox }
    service.shownState = state(claude: horse, revision: 2)
    await model.removePet("fox")
    #expect(service.petWrites == ["remove fox"])
    #expect(model.petSettings?.agents.first?.pet == "Horse")
}

@Test @MainActor func thePetsScreensDrawInLightAndDark() async throws {
    let (model, _) = board(state(claude: fox, added: [fox]))
    model.keepArt(PetArt(data: builtInPet(id: "sheepdog")), for: fox.picture)
    await model.loadPets(Set(["horse", "sheepdog", "drop", "bunny"].map { FfiPicture(id: $0, sheet: nil) }))
    for scheme in [SchemeID.cleanLight, .cleanDark] {
        try draw(NavigationStack { PetsView(model: model) }, "pets", scheme)
        model.shownPet = nil
        try draw(NavigationStack { AddPetView(model: model) }, "add", scheme)
        model.shownPet = ShownPet(offer: FfiOffer(id: "fox", name: "Fox", inDrover: true), picture: fox.picture)
        try draw(NavigationStack { AddPetView(model: model) }, "offer", scheme)
        model.shownPet = nil
    }
}

@MainActor private func draw(_ view: some View, _ name: String, _ scheme: SchemeID) throws {
    let dark = scheme == .cleanDark
    let host = NSHostingView(rootView: view.environment(\.look, Look(scheme: scheme, still: true))
        .environment(\.colorScheme, dark ? .dark : .light).frame(width: 390, height: 760))
    host.frame = CGRect(x: 0, y: 0, width: 390, height: 760)
    host.layoutSubtreeIfNeeded()
    let bitmap = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
    host.cacheDisplay(in: host.bounds, to: bitmap)
    let png = try #require(bitmap.representation(using: .png, properties: [:]))
    #expect(png.count > 4_000)
    if let folder = ProcessInfo.processInfo.environment["CAPTURES"] {
        try png.write(to: URL(filePath: "\(folder)/apple-\(name)-\(dark ? "dark" : "light").png"))
    }
}
