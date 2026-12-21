// Thin Apple SwiftUI application entry point for iPhone, iPad, and macOS over `DroverUI` + `DroverFFI`.
//
// Server discovery order: `DROVER_SERVER` / `DROVER_TOKEN` env vars -> Keychain -> first-run setup sheet.
// Launch flags: `-fixtures`, `-tab <queue|events|lanes|ops>`, `-look <modern|terminal|scene>`,
// `-scheme <id>`, `-limits`, `-setup`, `-settings`.
import DroverUI
import SwiftUI

#if os(iOS)
    import UIKit
#endif

@main
struct DroverApp: App {
    @State private var model = Launch.makeModel()

    init() {
        ForegroundNotificationDelegate.install()
    }

    var body: some Scene {
        WindowGroup {
            RootView(model: model)
        }
        #if os(macOS)
            .defaultSize(width: 1200, height: 820)
        #endif
    }
}

@MainActor
private enum Launch {
    static func makeModel() -> BoardModel {
        BoardModel.launch(
            arguments: ProcessInfo.processInfo.arguments,
            environment: ProcessInfo.processInfo.environment,
            credentials: ServerKeychain(),
            cachePath: offlineCachePath(),
            actorName: deviceActor
        )
    }

    private static var deviceActor: String {
        #if os(macOS)
            "mac"
        #else
            UIDevice.current.userInterfaceIdiom == .pad ? "ipad" : "iphone"
        #endif
    }

    private static func offlineCachePath() -> String? {
        guard let dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first else {
            return nil
        }
        let folder = dir.appendingPathComponent("Drover", isDirectory: true)
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        return folder.appendingPathComponent("board-cache.json").path
    }
}
