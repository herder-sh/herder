import HerderKit
import SwiftUI
#if HERDER_DIRECT
import Sparkle
#endif

@main
struct HerderApp: App {
    #if os(iOS)
    // Hands the hubs this device's push token; see PushNotifications.swift.
    @UIApplicationDelegateAdaptor(PushAppDelegate.self) private var pushDelegate
    #endif
    #if HERDER_DIRECT
    // The direct-download Mac app updates itself from herder.sh/appcast.xml (SUFeedURL).
    private let updates = Updates()
    #endif

    init() {
        // Siri learns the projects its phrases can name (Intents.swift).
        HerderShortcuts.updateAppShortcutParameters()
        #if os(macOS)
        // An update replaced the daemon this app bundles: run the new one.
        restartThisMacAgentIfUpdated()
        #endif
    }

    var body: some Scene {
        #if HERDER_DIRECT
        HerderScene()
            .commands {
                CommandGroup(after: .appInfo) {
                    Button("Check for Updates…") { updates.controller.checkForUpdates(nil) }
                }
            }
        #else
        HerderScene()
        #endif
    }
}

#if HERDER_DIRECT
/// Sparkle's updater: it checks on launch and every day, and installs what it finds once you
/// agree, in Sparkle's own window.
@MainActor
final class Updates {
    let controller = SPUStandardUpdaterController(startingUpdater: true, updaterDelegate: nil,
                                                  userDriverDelegate: nil)

    init() {
        let updater = controller.updater
        updater.automaticallyChecksForUpdates = true
        updater.updateCheckInterval = 24 * 60 * 60
        updater.checkForUpdatesInBackground()
    }
}
#endif
