// The app icon setting against a stand-in for the system, which owns the chosen icon.
@testable import DroverUI
import Foundation
import Testing

@MainActor
private final class IconHost {
    struct Refused: Error {}

    var shown: String?
    var refuses = false

    func launch() -> AppIconSetting {
        let setting = AppIconSetting()
        setting.connect(device: "iPhone", current: shown) { [self] name in
            if refuses { throw Refused() }
            shown = name
        }
        return setting
    }
}

@Test @MainActor func appIconMatchesTheDeviceByDefault() {
    let setting = IconHost().launch()
    #expect(setting.isAvailable)
    #expect(setting.choice == .matchDevice)
    #expect(AppIconChoice.allCases.map { $0.label(device: setting.device) } == ["Match iPhone", "Light", "Dark"])
}

@Test @MainActor func appIconChoiceChangesTheIconAndSurvivesARestart() async throws {
    let host = IconHost()
    for (choice, name) in [(AppIconChoice.dark, "AppIconDark"), (.light, "AppIconLight"), (.matchDevice, nil)] {
        try await host.launch().choose(choice)
        #expect(host.shown == name)
        #expect(host.launch().choice == choice)
    }
}

@Test @MainActor func refusedAppIconKeepsThePreviousChoice() async throws {
    let host = IconHost()
    let setting = host.launch()
    try await setting.choose(.light)
    host.refuses = true
    await #expect(throws: IconHost.Refused.self) { try await setting.choose(.dark) }
    #expect(setting.choice == .light)
    #expect(host.shown == "AppIconLight")
    #expect(!setting.isChanging)
}

@Test @MainActor func appIconSettingIsAbsentWithoutASystemSetting() async throws {
    let setting = AppIconSetting()
    try await setting.choose(.dark)
    #expect(!setting.isAvailable)
    #expect(setting.choice == .matchDevice)
}
