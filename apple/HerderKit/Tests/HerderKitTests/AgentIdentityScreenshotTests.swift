#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws the session list beside the personal agent's session open in full at the Mac's width, at
/// rest and waiting for the person, in light and dark: the agent under its own mark and name, apart
/// from the sessions. Not the whole window, whose sidebar lists the unsent drafts of whoever runs
/// it. Attaches each; with `HERDER_SCREENSHOT_DIR` set, also writes them there as
/// `agent-identity-<what>-<appearance>.png`. Everything in it is made up.
@MainActor @Suite(.serialized) struct AgentIdentityScreenshotTests {
    private typealias Chat = AgentScript
    static let key = SessionKey(hostId: "studio", sessionId: id("AA"))
    static let app = "github.com/acme/app"

    @Test(arguments: [false, true], ["dark", "light"])
    func drawsTheAgentsChat(asks: Bool, appearance: String) async throws {
        let fleet = try Self.sampleFleet(asks: asks)
        // The lists rebuild a moment after the sessions change.
        try await Task.sleep(for: .milliseconds(300))
        let suite = "agent-identity-\(UUID().uuidString)"
        let store = try #require(UserDefaults(suiteName: suite))
        defer { store.removePersistentDomain(forName: suite) }
        let dark = appearance == "dark"
        let size = CGSize(width: 1240, height: 720)
        let drafts = PromptDrafts(directory: temporaryProfile())
        let view = HStack(spacing: 0) {
            BoardView(fleet: fleet, selection: .constant(Self.key)).padding(.top, Space.p12).frame(width: 380)
            Rectangle().fill(Theme.stroke).frame(width: 1)
            SessionView(fleet: fleet, key: Self.key, drafts: drafts, open: { _ in })
        }
        .background(.ground)
        let host = NSHostingView(rootView: view.defaultAppStorage(store).environment(\.colorScheme, dark ? .dark : .light))
        host.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        host.frame = NSRect(origin: .zero, size: size)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        for _ in 0..<8 {
            host.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(100))
        }
        let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        let png = try #require(rep.representation(using: .png, properties: [:]))
        let file = "agent-identity-\(asks ? "asks" : "rests")-\(appearance).png"
        Attachment.record(png, named: file)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(file))
        }
    }

    /// The id of a session made now, as the list groups sessions by the day their ids say.
    static func id(_ suffix: String) -> SessionId {
        let digits = Array("0123456789ABCDEFGHJKMNPQRSTVWXYZ")
        var time = UInt64(Date.now.timeIntervalSince1970 * 1000), stamp = ""
        for _ in 0..<10 { (stamp, time) = (String(digits[Int(time % 32)]) + stamp, time / 32) }
        return stamp + String(repeating: "0", count: 14) + suffix
    }

    /// Ada's agent Juniper, handling a note its chat does not show, or with a question for Ada;
    /// two sessions under it. Its machine wrote a title from the conversation, as older ones do.
    static func sampleFleet(asks: Bool = false) throws -> Fleet {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        let others = [id("AB"): "Add a dark theme", id("AC"): "Speed up the search page"]
        var studio = machine("studio", name: "studio", sessions: [key.sessionId] + others.keys.sorted(),
                             hosts: [FleetHost(hostId: "studio", hostName: "studio", online: true, lastSeen: "")], personId: "p1")
        for index in studio.sessions.indices.dropFirst() { studio.sessions[index].projectId = Self.app }
        studio.sessions[0].chat = true
        studio.sessions[0].personalAgent = "p1"
        studio.sessions[0].title = "Juniper"
        studio.sessions[0].summary = "The sign-in fix is merged; the release notes wait for your read."
        fleet.setMachinesForTesting([studio])
        fleet.personalAgent = PersonalAgent(enabled: true, name: "Juniper", named: true, defaultName: "Collie", prompt: "")

        let last = asks
            ? Chat.turn("t2", [Chat.note("t2")], [
                .questionAsked(questionId: "q", turnId: "t2", text: "Publish the release notes now?", choices: ["Publish", "Wait"],
                               multiSelect: false, routedTo: .user, reason: nil),
                .sessionStatusChanged(status: .needsYou, retryAt: nil)], ends: false)
            : Chat.turn("t2", [Chat.note("t2")], Chat.runs("t2"), ends: false)
        let bodies = [Chat.created, .titleChanged(title: "Fix sign-in button on small screens", source: .auto)]
            + Chat.turn("t1", [Chat.asks("t1", "The sign-in button does nothing on small screens. Can you get it fixed?")],
                        Chat.runs("t1") + [Chat.says("t1", "It is fixed and merged in PR 1342. The button works on every screen size now.")])
            + last
        apply(bodies, to: key, in: fleet)
        for (id, title) in others {
            apply([created(), .titleChanged(title: title, source: .auto),
                   .itemAdded(item: Chat.item("c1", "a", .assistantMessage(text: "The first version is ready to try."))),
                   .sessionStatusChanged(status: .idle, retryAt: nil)],
                  to: SessionKey(hostId: "studio", sessionId: id), in: fleet)
        }
        return fleet
    }

    private static func apply(_ bodies: [EventBody], to key: SessionKey, in fleet: Fleet) {
        var script = Script(key.sessionId, host: key.hostId)
        fleet.applyForTesting(SessionUpdate(events: bodies.enumerated().map { index, body in
            var event = script.event(body)
            event.at = Date.now.addingTimeInterval(Double(index - bodies.count) * 3).ISO8601Format()
            return event
        }, streaming: []), to: key)
    }
}
#endif
