#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws a child's approval where the user looks: the Board's Needs you, and the parent
/// session's view above its composer, at the Mac's and the iPhone's widths. Attaches each; with
/// `HERDER_SCREENSHOT_DIR` set, also writes them there as `child-request-<where>-<device>.png`.
@MainActor @Suite(.serialized) struct ChildRequestScreenshotTests {
    private static let lead = SessionKey(hostId: "studio", sessionId: "01KA00000000000000000000AA")

    @Test(arguments: [("mac", 900.0), ("iphone", 390.0)])
    func drawsTheBoardsNeedsYou(device: String, width: Double) async throws {
        let fleet = try await sampleFleet()
        let board = NavigationStack { BoardView(fleet: fleet, query: "") }.background(.ground)
        try await shoot(board, size: CGSize(width: width, height: 760), named: "child-request-board-\(device).png")
    }

    @Test(arguments: [("mac", 900.0), ("iphone", 390.0)])
    func drawsTheParentsCard(device: String, width: Double) async throws {
        let fleet = try await sampleFleet()
        let session = NavigationStack { SessionView(fleet: fleet, key: Self.lead) }
        try await shoot(session, size: CGSize(width: width, height: 760), named: "child-request-parent-\(device).png")
    }

    /// A lead session that spawned two agents, one waiting on the user's approval of a command.
    private func sampleFleet() async throws -> Fleet {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        let ids = [Self.lead.sessionId, "01KA00000000000000000000AB", "01KA00000000000000000000AC"]
        var studio = machine("studio", name: "studio", sessions: ids, projects: [
            Project(projectId: "github.com/acme/herder", name: "herder", paths: [], defaultPermissionMode: nil,
                    defaultAccount: nil, setupCommand: nil),
        ])
        for index in studio.sessions.indices {
            studio.sessions[index].projectId = "github.com/acme/herder"
            if index > 0 { studio.sessions[index].parent = Self.lead.sessionId }
        }
        fleet.setMachinesForTesting([studio])
        let tasks = ["Ship 0.26.2", "Fix the flaky reconnect test", "Update the changelog"]
        for (index, id) in ids.enumerated() {
            var script = Script(id, host: "studio")
            var events = [script.event(created(task: tasks[index], parent: index == 0 ? nil : Self.lead.sessionId,
                                               branch: "herder/\(index)"))]
            if index == 1 {
                events.append(script.event(.turnStarted(turnId: "t")))
                events.append(script.event(.approvalRequested(
                    approvalId: "a", turnId: "t", toolCallId: "i",
                    summary: "Bash: cargo test -p herder-client-core --test reconnect", routedTo: .user, reason: nil,
                    secret: nil, secretRequest: nil)))
            }
            fleet.applyForTesting(SessionUpdate(events: events, streaming: []), to: script.key)
        }
        // The lists rebuild a moment after the sessions change.
        try await Task.sleep(for: .milliseconds(300))
        return fleet
    }

    private func shoot(_ content: some View, size: CGSize, named name: String) async throws {
        let view = content
            .frame(width: size.width, height: size.height)
            .environment(\.colorScheme, .dark)
        let host = NSHostingView(rootView: view)
        host.appearance = NSAppearance(named: .darkAqua)
        host.frame = NSRect(origin: .zero, size: size)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        for _ in 0..<5 {
            host.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(100))
        }
        let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        let png = try #require(rep.representation(using: .png, properties: [:]))
        Attachment.record(png, named: name)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name))
        }
    }
}
#endif
