// Forwards what iOS only gives to an application delegate: launch, for the app icon, and APNs device tokens.
#if os(iOS)
    import DroverUI
    import UIKit

    internal final class PushDelegate: NSObject, UIApplicationDelegate {
        internal static weak var model: BoardModel?
        private static let watch = LiveWatch()

        /// Connects push, Live Activities and notification taps to `model` before launch finishes.
        internal static func attach(_ model: BoardModel) {
            self.model = model
            watch.attach(model)
            model.push.requestDeviceToken = { UIApplication.shared.registerForRemoteNotifications() }
        }

        internal func application(
            _ application: UIApplication,
            didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
        ) -> Bool {
            if application.supportsAlternateIcons {
                Self.model?.appIcon.connect(
                    device: UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "iPhone",
                    current: application.alternateIconName,
                    change: { try await application.setAlternateIconName($0) }
                )
            }
            return true
        }

        internal func application(
            _ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data
        ) {
            Self.model?.push.received(deviceToken: deviceToken)
        }

        internal func application(
            _ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: any Error
        ) {
            Self.model?.push.deviceTokenFailed(error.localizedDescription)
        }
    }
#endif
