// Thin Apple SwiftUI application entry point for iPhone, iPad, and macOS over `DroverUI` + `DroverFFI`.
//
// Server discovery order: `DROVER_SERVER` / `DROVER_TOKEN` env vars -> Keychain -> first-run setup sheet.
// Launch flags: `-fixtures`, `-tab <queue|events|lanes|jobs>`,
// `-scheme <id>`, `-limits`, `-setup`, `-settings`.
import DroverUI
import SwiftUI

#if os(iOS)
    import UIKit
#endif

@main
struct DroverApp: App {
    #if os(iOS)
        @UIApplicationDelegateAdaptor(PushDelegate.self) private var pushDelegate
    #endif
    @State private var model: BoardModel

    init() {
        let model = Launch.makeModel()
        _model = State(initialValue: model)
        ForegroundNotificationDelegate.board = model
        ForegroundNotificationDelegate.install()
        #if os(iOS)
            PushDelegate.attach(model)
        #endif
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
