import AgentActivity
import Foundation
import Testing

@Suite struct AgentActivityStateTests {
    /// Apple allows a Live Activity 4 KB: of long speech the latest words show.
    @Test func longWordsFit() throws {
        let words = "first " + String(repeating: "é ", count: 5_000) + "last"
        let said = AgentActivityState(.listening, "Listening", text: words)
        #expect(said.text?.hasPrefix("…") == true && said.text?.hasSuffix("last") == true)
        #expect(try JSONEncoder().encode(said).count < 2_000)
        #expect(AgentActivityState(.listening, "Listening", text: "").text == nil)
    }

    /// One left behind by a herder that was closed never goes on saying that it listens.
    @Test func aStateLeftBehindSaysSo() {
        let listening = AgentActivityState(.listening, "Listening", text: "Merge the", action: .send)
        #expect(listening.shown(stale: false) == listening)
        let left = listening.shown(stale: true)
        #expect(left.kind == .failed && left.text == nil && left.action == nil)
        let ended = AgentActivityState(.ended, "Sent to Juniper")
        #expect(ended.shown(stale: true) == ended)
    }
}

#if os(macOS)
import AppKit
@testable import HerderKit
import SwiftUI

/// Draws every state of the Live Activity as wide as an iPhone's Lock Screen shows it. Attaches
/// them; with `HERDER_SCREENSHOT_DIR` set, also writes them there as `agent-activity-<part>.png`.
/// Everything in them is made up, and the buttons are plain ones: the extension's run intents.
@MainActor @Suite struct AgentActivityScreenshotTests {
    @Test func drawsEveryState() async throws {
        let voice = AgentVoice(outside: true), name = "Juniper"
        func shown(_ state: AgentVoice.State) -> AgentActivityState { AgentControl.shown(state, voice: voice, name: name) }
        try await shoot([
            shown(.listening),
            AgentActivityState(.listening, "Listening", text: "How is the sign-in fix going, and are the release notes ready",
                               hint: "Ends when you stop talking.", action: .send),
            shown(.finishing), shown(.sent(answered: false)), shown(.idle),
            AgentControl.arrived(name: name), AgentControl.unsure(name: name), AgentControl.unfinished,
        ], named: "talking")
        try await shoot([
            shown(.takenBack), shown(.silent), shown(.problem(.kept)), shown(.problem(.notSent)), shown(.problem(.away)),
            shown(.problem(.microphone("The microphone could not start. Another app may be using it."))),
            shown(.problem(.recognition("No speech model for this language."))), shown(.problem(.off)), shown(.problem(.noHub)),
            shown(.listening).shown(stale: true),
        ], named: "ends")
    }

    private func shoot(_ states: [AgentActivityState], named part: String) async throws {
        let sheet = VStack(spacing: 12) {
            ForEach(states.indices, id: \.self) { index in
                AgentActivityView(name: "Juniper", state: states[index]) { action in
                    Button(action == .send ? "Send" : "Undo") {}
                }
                .padding(16)
                .background(.black.opacity(0.75), in: .rect(cornerRadius: 24))
            }
        }
        .padding(16).frame(width: 393).background(Color(white: 0.25)).environment(\.colorScheme, .dark)
        let host = NSHostingView(rootView: sheet)
        host.appearance = NSAppearance(named: .darkAqua)
        host.frame = NSRect(origin: .zero, size: host.fittingSize)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        try await Task.sleep(for: .milliseconds(200))
        let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        let png = try #require(rep.representation(using: .png, properties: [:]))
        Attachment.record(png, named: "agent-activity-\(part).png")
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent("agent-activity-\(part).png"))
        }
    }
}
#endif
