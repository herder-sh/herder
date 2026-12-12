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
                    // The herder command in Terminal, or a link to a moved app fixed.
                    Button("Install Command-Line Tool…") { installCommandLineTool() }
                }
            }
        #else
        HerderScene()
        #endif
    }
}

#if HERDER_DIRECT
/// Sparkle's updater: it checks on launch and every day. A newer app that a scheduled check
/// finds is a quiet row in Hub › Updates (`AppUpdate`, Sparkle's gentle reminders) rather than a
/// window at launch; Check for Updates… still shows Sparkle's own window.
@MainActor
final class Updates {
    /// Sparkle holds its delegates weakly.
    private let reminders: UpdateReminders
    let controller: SPUStandardUpdaterController

    init() {
        let reminders = UpdateReminders()
        self.reminders = reminders
        controller = SPUStandardUpdaterController(startingUpdater: true, updaterDelegate: reminders,
                                                  userDriverDelegate: reminders)
        let updater = controller.updater
        updater.automaticallyChecksForUpdates = true
        updater.updateCheckInterval = 24 * 60 * 60
        let standard = controller
        let app = AppUpdate(
            automaticallyDownloads: updater.automaticallyDownloadsUpdates,
            update: {
                // Downloaded silently: install it and relaunch now. Otherwise bring Sparkle's
                // window for the update found forward.
                if let install = reminders.installNow {
                    install()
                } else {
                    standard.checkForUpdates(nil)
                }
            },
            setAutomaticallyDownloads: { standard.updater.automaticallyDownloadsUpdates = $0 })
        reminders.app = app
        AppUpdate.shared = app
        updater.checkForUpdatesInBackground()
    }
}

/// Shows what Sparkle finds on a schedule in Hub › Updates, and clears it once the update is
/// installed or put off.
// @preconcurrency: Sparkle calls both on the main thread, but only newer Sparkles mark them so.
@MainActor
final class UpdateReminders: NSObject, @preconcurrency SPUUpdaterDelegate,
    @preconcurrency SPUStandardUserDriverDelegate {
    weak var app: AppUpdate?
    /// Installs an update downloaded in the background and relaunches.
    var installNow: (() -> Void)?

    var supportsGentleScheduledUpdateReminders: Bool { true }

    func standardUserDriverShouldHandleShowingScheduledUpdate(_ update: SUAppcastItem,
                                                              andInImmediateFocus immediateFocus: Bool) -> Bool {
        false
    }

    func standardUserDriverWillHandleShowingUpdate(_ handleShowingUpdate: Bool, forUpdate update: SUAppcastItem,
                                                   state: SPUUserUpdateState) {
        app?.found = AppUpdate.Found(version: update.displayVersionString, ready: state.stage != .notDownloaded)
    }

    func standardUserDriverWillFinishUpdateSession() {
        app?.found = nil
        installNow = nil
    }

    func updater(_ updater: SPUUpdater, willInstallUpdateOnQuit item: SUAppcastItem,
                 immediateInstallationBlock immediateInstallHandler: @escaping () -> Void) -> Bool {
        installNow = immediateInstallHandler
        app?.found = AppUpdate.Found(version: item.displayVersionString, ready: true)
        return true
    }
}
#endif
