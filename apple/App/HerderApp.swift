import HerderKit
import SwiftUI

@main
struct HerderApp: App {
    #if os(iOS)
    // Hands the hubs this device's push token; see PushNotifications.swift.
    @UIApplicationDelegateAdaptor(PushAppDelegate.self) private var pushDelegate
    #endif

    init() {
        // Siri learns the projects its phrases can name (Intents.swift).
        HerderShortcuts.updateAppShortcutParameters()
    }

    var body: some Scene {
        HerderScene()
    }
}
