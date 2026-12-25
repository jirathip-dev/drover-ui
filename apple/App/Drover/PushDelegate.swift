// Forwards the APNs device token callbacks iOS only gives to an application delegate.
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
