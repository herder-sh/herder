#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws a personal agent's chat at the Mac's and the iPhone's widths: the conversation alone,
/// and with the agent's activity. Attaches each; with `HERDER_SCREENSHOT_DIR` set, also writes
/// them there as `agent-chat-<off|on>-<device>.png`. Everything in it is made up.
@MainActor @Suite(.serialized) struct AgentChatScreenshotTests {
    private typealias Chat = AgentScript
    static let key = SessionKey(hostId: "box", sessionId: "01KB00000000000000000000BA")
    /// Its helpers: the login page's, the one that watches its pull request, the release notes'.
    static let helpers: [(id: SessionId, title: String)] = [
        ("01KB00000000000000000000BB", "Fix the login page"), ("01KB00000000000000000000BC", "PR 1342 helper"),
        ("01KB00000000000000000000BD", "Release notes helper"),
    ]

    @Test(arguments: [("mac", 900.0, 1060.0), ("iphone", 390.0, 1060.0)], [false, true])
    func drawsTheAgentsChat(device: (name: String, width: Double, height: Double), activity: Bool) async throws {
        let fleet = try Self.sampleFleet()
        UserDefaults.standard.set(activity, forKey: "showAgentActivity")
        defer { UserDefaults.standard.removeObject(forKey: "showAgentActivity") }
        // The lists rebuild a moment after the sessions change.
        try await Task.sleep(for: .milliseconds(300))
        let session = NavigationStack { SessionView(fleet: fleet, key: Self.key) }
            .environment(\.touchLayout, device.name == "iphone")
        try await ChildReportsScreenshotTests().shoot(
            session, size: CGSize(width: device.width, height: device.height),
            named: "agent-chat-\(activity ? "on" : "off")-\(device.name).png")
    }

    /// Ada's agent: asked to fix the login page, it started a helper, kept a note about it to
    /// itself, told Ada it was merged, answered another question, and is handling a note now,
    /// with another and a message of Ada's behind it.
    static func sampleFleet() throws -> Fleet {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        func note(_ turn: String, _ from: Int, _ line: String, _ text: String) -> EventBody {
            .itemAdded(item: Item(agentMessage: about(from, line), parentCallId: nil, id: "n", turnId: turn,
                                  body: .userMessage(text: text, attachments: [])))
        }
        func about(_ from: Int, _ line: String) -> AgentMessage {
            AgentMessage(senderSessionId: helpers[from].id, messageId: "herder-note:\(line)", hopCount: 1, permissionCeiling: .fullAccess,
                         note: NoteAbout(line: line, request: nil))
        }
        let answer = "Update its ledger entry. Tell your person only when the work is done (merged, deployed), blocked, or needs their decision."
        var box = machine("box", name: "box", sessions: [key.sessionId] + helpers.map(\.id),
                          hosts: [FleetHost(hostId: "box", hostName: "box", online: true, lastSeen: "")], personId: "p1")
        box.sessions[0].chat = true
        box.sessions[0].personalAgent = "p1"
        box.sessions[0].title = "Ada's agent"
        box.sessions[0].status = .running
        box.sessions[0].queue = [
            QueuedPrompt(promptId: "1", text: "[herder] Your helper \"PR 1342 helper\" finished a turn. \(answer)", images: 0, by: nil,
                         agentMessage: about(1, "PR 1342 helper finished")),
            QueuedPrompt(promptId: "2", text: "Also check the sign-up page, please", images: 0, by: nil, agentMessage: nil),
        ]
        for (index, helper) in helpers.enumerated() {
            box.sessions[index + 1].parent = key.sessionId
            box.sessions[index + 1].title = helper.title
        }
        box.sessions[1].summary = "Makes the sign-in button work on small screens."
        fleet.setMachinesForTesting([box])

        let bodies = [Chat.created]
            + Chat.turn("t1", [Chat.asks("t1", "The sign-in button does nothing on small screens. Can you get it fixed?")],
                        [.childSpawned(childSessionId: helpers[0].id, hostId: nil, task: "Fix the login page"),
                         Chat.says("t1", "I started a helper on it. I'll tell you when it is merged.")])
            + Chat.turn("t2", [note("t2", 0, "Fix the login page asked a question",
                                    "[herder] Your helper \"Fix the login page\" asks: Should the button keep its colour? \(answer)")],
                        Chat.runs("t2") + [Chat.says("t2", "(quiet)")])
            + Chat.turn("t3", [note("t3", 1, "PR 1342 helper finished",
                                    "[herder] Your helper \"PR 1342 helper\" finished a turn. Its final message: \"Merged after CI passed.\" \(answer)")],
                        Chat.runs("t3") + [Chat.says("t3", "Let me check that it is merged.", id: "p"),
                                           Chat.says("t3", "The login page is fixed and merged in PR 1342. The button works on every screen size now.")])
            + Chat.turn("t4", [Chat.asks("t4", "Great, thanks. Is anything else open?")],
                        Chat.runs("t4") + [Chat.says("t4", "Only the release notes. They are drafted and wait for your read.")])
            + Chat.turn("t5", [note("t5", 2, "Release notes helper finished",
                                    "[herder] Your helper \"Release notes\" finished a turn. Its final message: \"No changes since the last draft.\" \(answer)")],
                        Chat.runs("t5"), ends: false)
        var script = Script(key.sessionId, host: "box")
        fleet.applyForTesting(SessionUpdate(events: bodies.enumerated().map { index, body in
            // The running turn started a moment ago.
            var event = script.event(body)
            event.at = Date.now.addingTimeInterval(Double(index - bodies.count) * 3).ISO8601Format()
            return event
        }, streaming: [
            Chat.item("t5", "s", .assistantMessage(text: "The helper changed nothing, so there is")),
        ]), to: key)
        for helper in helpers {
            var child = Script(helper.id, host: "box")
            fleet.applyForTesting(SessionUpdate(events: [
                created(task: helper.title, parent: key.sessionId), .turnStarted(turnId: "h1"),
                .turnCompleted(turnId: "h1", usage: nil), .sessionStatusChanged(status: .idle, retryAt: nil),
            ].map { child.event($0) }, streaming: []), to: child.key)
        }
        return fleet
    }
}
#endif
