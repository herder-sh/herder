import SwiftUI
import WatchLink

/// Sessions to show without an iPhone, for the screenshots (`-demo`) and the previews. The
/// screenshots open a screen straight away with `-screen <name>`: sessions, loading (the iPhone
/// has not answered yet), refreshing (the list kept from last time, while it is asked again),
/// read, listening, heard, sent, sending, send-failed, unavailable, widget.
enum Demo {
    static var on: Bool { CommandLine.arguments.contains("-demo") }

    /// The screen `-screen` asks for.
    static var screen: String? {
        let arguments = CommandLine.arguments
        guard let index = arguments.firstIndex(of: "-screen"), index + 1 < arguments.count else { return nil }
        return arguments[index + 1]
    }

    static let fleetLink = WatchSession.id(host: "demo", session: "p22-fleet-link")
    static let sent = "Drop it. Nobody’s on 20 anymore. Then open the PR."

    /// Where the navigation starts for `screen`.
    static var path: [Route] {
        switch screen {
        case "read", "listening", "heard": [.read(id: fleetLink, title: "p22-fleet-link")]
        case "sent", "sending", "send-failed": [.read(id: fleetLink, title: "p22-fleet-link"), .sent(id: fleetLink, title: "p22-fleet-link", text: sent)]
        default: []
        }
    }

    static var sessions: [WatchSession] {
        let now = Date.now
        func ago(_ minutes: Double) -> Date { now.addingTimeInterval(-minutes * 60) }
        return WatchList.ordered([
            WatchSession(id: fleetLink, title: "p22-fleet-link", state: .needsYou,
                         line: "Keep the old /fleet response, or drop it?", updatedAt: ago(3)),
            WatchSession(id: WatchSession.id(host: "demo", session: "fix-login-flake"), title: "fix-login-flake",
                         state: .needsYou, line: "Found it: a race in reconnect. Fix now?", updatedAt: ago(12)),
            WatchSession(id: WatchSession.id(host: "demo", session: "watch-mock"), title: "watch-mock",
                         state: .running, line: "", updatedAt: ago(4)),
            WatchSession(id: WatchSession.id(host: "demo", session: "release-notes"), title: "release-notes",
                         state: .idle, line: "The 0.27 notes are in the PR. Ready for review.", updatedAt: ago(52)),
            WatchSession(id: WatchSession.id(host: "demo", session: "docs-sweep"), title: "docs-sweep",
                         state: .idle, line: "Fixed 14 broken links across the docs.", updatedAt: ago(190)),
        ])
    }

    static var replies: [String: WatchReply] {
        let markdown = """
            The fleet link now names the person and their passkey.

            One thing before the PR: keep the old `/fleet` response, or drop it? Clients below API 21 \
            would break.

            ```diff
            - "fleet": "old"
            + "fleet": { "person": "…" }
            ```
            """
        return [fleetLink: WatchReply(id: fleetLink, title: "p22-fleet-link", state: .needsYou,
                                      text: WatchProse.plain(markdown))]
    }

    /// What the demo answers, as the iPhone would; on the screens that show it waiting, never.
    static func answer(_ request: WatchRequest) async -> WatchMessage {
        switch (screen, request) {
        case ("unavailable", _), ("send-failed", .send): return .unavailable
        case ("loading", _), ("refreshing", .sessions), ("sending", .send):
            try? await Task.sleep(for: .seconds(3600))
            return .unavailable
        case (_, .sessions): return .sessions(sessions)
        case (_, .reply(let id)):
            return .reply(replies[id] ?? WatchReply(id: id, title: "", state: .idle, text: "Nothing new here."))
        case (_, .speech): return .transcript(sent)
        case (_, .send), (_, .closed): return .ok
        }
    }

    /// The list the watch kept from last time, on the screen that shows it refreshing.
    static var kept: [WatchSession] { screen == "refreshing" ? sessions : [] }

    /// Reply is listening as the screen opens.
    static var speaking: Bool { screen == "listening" || screen == "heard" }
    /// Where Reply starts on its screen.
    static var speakStep: SpeakView.Step {
        switch screen {
        case "listening": .listening
        case "heard": .heard(sent)
        default: .starting
        }
    }
    /// The microphone's levels on the listening screen: a voice mid-sentence.
    static var speakLevels: [Float]? {
        guard screen == "listening" else { return nil }
        return [0.08, 0.12, 0.3, 0.55, 0.42, 0.7, 0.86, 0.6, 0.38, 0.5, 0.74, 0.92, 0.66, 0.45, 0.3, 0.52,
                0.68, 0.4, 0.22, 0.34, 0.18, 0.1]
    }
}

extension Demo {
    static var snapshot: WatchSnapshot { WatchSnapshot.of(sessions) }
}

/// The widget's faces on the demo sessions, as the Smart Stack and a watch face show them, for
/// the screenshots (`-screen widget`).
struct WidgetDemo: View {
    var body: some View {
        VStack(spacing: 14) {
            NeedsYouRectangle(snapshot: Demo.snapshot, date: .now)
                .padding(.horizontal, 13)
                .padding(.vertical, 10)
                .background(Color(white: 0.16), in: .rect(cornerRadius: 26))
            // A watch face's circle; outside one, its background draws square.
            NeedsYouCircle(snapshot: Demo.snapshot)
                .frame(width: 52, height: 52)
                .clipShape(.circle)
        }
        .padding(.horizontal, 8)
    }
}
