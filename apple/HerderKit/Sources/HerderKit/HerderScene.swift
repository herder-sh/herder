import Herder
import SwiftUI

/// The app's scene: shows the app's profile and ties its client to the app's lifecycle.
public struct HerderScene: Scene {
    /// The app's profile, opened once for the process.
    ///
    /// Not with each scene: SwiftUI makes the scene again whenever it evaluates the app's body,
    /// and a profile opened as a scene's initial state stays alive for as long as that scene
    /// value does, though SwiftUI shows the first one's. Each profile opened is a client that
    /// connects to every machine, so the app held two connections to each: the one it showed,
    /// and one nobody saw, suspended or woke, which had every list sent to it too and
    /// reconnected on its own.
    @MainActor static let opened = Profile.openDefault()

    /// The window that shows the fleet, by its id.
    static let window = "fleet"

    let profile = HerderScene.opened
    /// The demo, while it is open in place of the profile's fleet.
    @State private var demo: Fleet?
    @Environment(\.scenePhase) private var scenePhase

    public init() {
        Hangs.watch()
        // Off unless the person turned it on: nothing is shared before this says so.
        DiagnosticsSwitch.shared.apply()
        // A notification's tap or reply that launched the app comes to it.
        RequestNotifier.shared.start()
        #if os(macOS)
        AppCommands.shared.followHotkey()
        // The person talks to their agent from any app, with no window of herder's open.
        if case .opened(let fleet) = profile {
            fleet.keepFollowing()
            AgentVoiceMac.shared.start(fleet)
        }
        #endif
        #if os(iOS)
        // The watch app asks this app for everything it shows, even while this one is in the
        // background, so the bridge answers from launch.
        if case .opened(let fleet) = profile {
            WatchBridge.shared.start(fleet)
            AgentVoice.shared.fleet = fleet
            // The control records with no window of herder's open.
            AgentControl.shared.start(fleet)
        }
        #endif
    }

    public var body: some Scene {
        WindowGroup(id: Self.window) {
            switch profile {
            case .opened(let fleet):
                Group {
                    if let demo {
                        #if os(iOS)
                        // Stacked, not a safe-area inset: the iPhone's navigation bars ignore a
                        // top inset, so the banner would cover every pushed page's back button.
                        VStack(spacing: 0) {
                            DemoBanner { self.demo = nil }
                            FleetView(fleet: demo)
                        }
                        #else
                        FleetView(fleet: demo)
                            .safeAreaInset(edge: .top, spacing: 0) {
                                DemoBanner { self.demo = nil }
                            }
                        #endif
                    } else {
                        FleetView(fleet: fleet)
                            .safeAreaInset(edge: .bottom, spacing: 0) {
                                if DiagnosticsSwitch.shared.shouldAsk() {
                                    DiagnosticsAsk { DiagnosticsSwitch.shared.set($0) }
                                }
                            }
                            .overlay { Splash(fleet: fleet) }
                            // Every request that starts waiting for the user, a child's too, is
                            // a notification; the demo's are not.
                            .onChange(observing: { fleet.lists.requests }, initial: true) { _, _ in notify(fleet) }
                            // And every ask that joins a hub's list.
                            .onChange(observing: { fleet.pendingAsks }) { _, _ in notify(fleet) }
                            // The hubs push once this device has a machine to hear from.
                            .onChange(observing: { fleet.machines.isEmpty }, initial: true) { _, empty in
                                if !empty { RequestNotifier.shared.askForPush() }
                            }
                            .environment(\.exploreDemo) {
                                do {
                                    demo = try Fleet.demo()
                                } catch {
                                    fleet.toast = .failure("Could not open the demo", error)
                                }
                            }
                    }
                }
                // Dark only for now; light mode comes later.
                .preferredColorScheme(.dark)
            case .failed(let message):
                ContentUnavailableView(
                    "Cannot open the profile", systemImage: "exclamationmark.triangle",
                    description: Text(message))
            }
        }
        #if os(macOS)
        // herder draws its own window: the sidebar runs up under the traffic lights.
        .windowStyle(.hiddenTitleBar)
        // A fresh Mac's first window, Welcome, has room for the sheets it opens: sized from
        // Welcome alone it came up 450 points tall. Never bigger than the display, though: at
        // 1200 points on a 1024-point screen its edges and the session's right side were off it.
        .defaultWindowPlacement { _, context in
            let screen = context.defaultDisplay.visibleRect.size
            return WindowPlacement(.center, size: CGSize(width: min(1200, screen.width), height: min(800, screen.height)))
        }
        #endif
        .commands { HerderCommands() }
        .onChange(of: scenePhase) { _, phase in
            guard case .opened(let fleet) = profile else { return }
            switch phase {
            case .active:
                fleet.wake()
                #if os(iOS)
                AgentVoice.shared.returns()
                AgentControl.shared.voice.screen(shows: true)
                #endif
            #if os(iOS)
            // iOS freezes a backgrounded app and may kill its sockets; a Mac app keeps running
            // hidden or minimised, so it keeps reconnecting and keeps every list current.
            case .background:
                AgentControl.shared.voice.screen(shows: false)
                // The control, at work, has the client sleep once it is done.
                AgentVoice.shared.background { if !AgentControl.shared.busy { fleet.suspend() } }
            #endif
            default: break
            }
        }
        #if os(macOS)
        // An artifact opens in a large window of its own, which remembers its frame.
        WindowGroup("Artifact", for: ArtifactViewer.Ref.self) { $ref in
            if case .opened(let fleet) = profile, let ref {
                ArtifactViewer(fleet: fleet, key: ref.key, start: ref.id)
            }
        }
        .defaultWindowPlacement { _, context in
            let screen = context.defaultDisplay.visibleRect
            return WindowPlacement(size: CGSize(width: screen.width * 0.9, height: screen.height * 0.9))
        }
        .windowToolbarStyle(.unified)
        Settings {
            HerderSettings().preferredColorScheme(.dark)
        }
        #endif
    }

    /// Notifies of the requests and the hubs' asks that start waiting.
    @MainActor private func notify(_ fleet: Fleet) {
        RequestNotifier.shared.show(
            fleet.lists.requests, asks: fleet.hubConnected ? fleet.pendingAsks : nil,
            hubs: fleet.machines.contains(where: \.isHub), place: { fleet.projectName($0.ask.projectId) },
            key: fleet.key(of:))
    }
}
