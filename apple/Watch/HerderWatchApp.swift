import SwiftUI
import WatchLink

/// herder on the wrist: read what an agent said, answer it by voice. Nothing else.
@main
struct HerderWatchApp: App {
    private let link = PhoneLink.shared
    @State private var path = Demo.path
    @Environment(\.scenePhase) private var scenePhase

    var body: some Scene {
        WindowGroup {
            if Demo.screen == "widget" {
                WidgetDemo()
            } else {
                screens
            }
        }
        // The iPhone sent the widget's snapshot while the app was not running.
        .backgroundTask(.watchConnectivity) {
            await PhoneLink.shared.receivePending()
        }
    }

    private var screens: some View {
        NavigationStack(path: $path) {
            SessionsView(link: link)
                .navigationDestination(for: Route.self) { route in
                    switch route {
                    case .read(let id, let title):
                        ReadView(link: link, id: id, title: title, path: $path)
                    case .sent(let id, let title, let text):
                        SentView(link: link, id: id, title: title, text: text, path: $path)
                    }
                }
        }
        .background(Color.black)
        .onChange(of: scenePhase) { old, phase in
            switch phase {
            // Back on the wrist: what the screen shows may have moved on.
            case .active where old == .background:
                Task {
                    if case .read(let id, _)? = path.last { await link.open(id) } else { await link.open() }
                }
            case .background: link.close()
            default: break
            }
        }
    }
}

/// The screens past the list.
enum Route: Hashable {
    case read(id: String, title: String)
    /// What you sent to a session, until it answers.
    case sent(id: String, title: String, text: String)
}
