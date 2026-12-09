#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws a lead session whose agents reported five times while one of them waits on the user's
/// approval, at the Mac's and the iPhone's widths. Attaches each; with `HERDER_SCREENSHOT_DIR`
/// set, also writes them there as `child-reports-<what>-<device>.png`.
@MainActor @Suite(.serialized) struct ChildReportsScreenshotTests {
    static let lead = SessionKey(hostId: "studio", sessionId: "01KB00000000000000000000AA")
    static let children: [(id: SessionId, task: String, reports: [String])] = [
        ("01KB00000000000000000000AB", "Fix the flaky reconnect test", [
            "## Reconnect test\n\nThe flake was a race between the ping timer and the close frame. Fixed in #1931; CI is green.",
        ]),
        ("01KB00000000000000000000AC", "Update the changelog", [
            "Drafted the 0.29 entries from the PRs merged since 0.28.0.",
            "## Changelog\n\n- Added the 0.29 section\n- Grouped the fixes by app\n- Linked every PR",
        ]),
        ("01KB00000000000000000000AD", "Bump the cargo group", [
            "Bumped 14 crates; `cargo test --workspace` passes. Opened #1933.",
        ]),
        ("01KB00000000000000000000AE", "Write the release notes", [
            "The release notes are in docs/releases/0.29.md, ready for review.",
        ]),
        ("01KB00000000000000000000AF", "Check the iOS build on a simulator", []),
    ]

    @Test(arguments: [("mac", 900.0), ("iphone", 390.0)])
    func drawsTheLeadsTranscript(device: String, width: Double) async throws {
        let fleet = try await Self.sampleFleet()
        let session = NavigationStack { SessionView(fleet: fleet, key: Self.lead) }
            .environment(\.touchLayout, device == "iphone")
        try await shoot(session, size: CGSize(width: width, height: 760), named: "child-reports-session-\(device).png")
    }

    /// The inspector on the agents, the last to report open: in the Mac's pane, and in the
    /// iPhone's sheet.
    @Test(arguments: [("mac", 300.0), ("iphone", 390.0)])
    func drawsTheInspectorsAgents(device: String, width: Double) async throws {
        let fleet = try await Self.sampleFleet()
        UserDefaults.standard.set(InspectorTab.agents, forKey: "inspectorTab")
        defer { UserDefaults.standard.removeObject(forKey: "inspectorTab") }
        let inspector = SessionInspector(fleet: fleet, key: Self.lead, agent: .constant(Self.children[1].id), open: { _ in })
            .environment(\.touchLayout, device == "iphone")
        try await shoot(inspector, size: CGSize(width: width, height: 760), named: "child-reports-inspector-\(device).png")
    }

    /// The lead's transcript is the owner's conversation with it: its agents' plain reports
    /// are one line, while what needs the owner stays in view: the approval an agent waits on,
    /// above the composer, and the report of a turn that failed, in full.
    @Test func aPlainReportLeavesTheTranscriptWhileWhatNeedsTheOwnerStays() async throws {
        let fleet = try await Self.sampleFleet()
        func blocks() -> [TranscriptBlock] {
            fleet.transcript(Self.lead).filter { if case .working = $0 { false } else { true } }
        }
        let lines = blocks().compactMap { block -> [ChildReport]? in
            if case .reports(_, let reports) = block { reports } else { nil }
        }
        #expect(lines.map(\.count) == [5])
        #expect(!blocks().contains { if case .report = $0 { true } else { false } })
        #expect(!blocks().contains { $0.searchText.contains("ping timer") })
        // The lists rebuild a moment after the sessions change.
        for _ in 0..<40 where fleet.lists.requests(under: Self.lead).isEmpty {
            try await Task.sleep(for: .milliseconds(100))
        }
        #expect(fleet.lists.requests(under: Self.lead).map(\.session.key) == [
            SessionKey(hostId: "studio", sessionId: Self.children[4].id),
        ])

        // The cargo group's next turn fails, and it reports so: that report stands.
        let cargo = SessionKey(hostId: "studio", sessionId: Self.children[2].id)
        var child = Script(cargo.sessionId, host: "studio")
        for _ in 0..<4 { _ = child.event(.turnStarted(turnId: "c1")) }
        fleet.applyForTesting(SessionUpdate(events: [
            child.event(.turnStarted(turnId: "c2")),
            child.event(.turnFailed(turnId: "c2", error: TurnError(class: .fatal, message: "cargo update failed"))),
        ], streaming: []), to: cargo)
        var lead = Script(Self.lead.sessionId, host: "studio")
        for _ in 0..<20 { _ = lead.event(.turnStarted(turnId: "x")) }
        fleet.applyForTesting(SessionUpdate(events: [
            lead.event(.childReported(childSessionId: cargo.sessionId, turnId: "c2", summary: "The turn failed: cargo update failed.")),
        ], streaming: []), to: Self.lead)
        guard case .report(let stands) = blocks().last else {
            Issue.record("unexpected blocks: \(blocks())")
            return
        }
        #expect(stands.summary == "The turn failed: cargo update failed.")
    }

    /// A lead that spawned five agents: four reported, one of them twice, all in a row, and the
    /// fifth waits on the user's approval of a command.
    static func sampleFleet() async throws -> Fleet {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        let ids = [lead.sessionId] + children.map(\.id)
        var studio = machine("studio", name: "studio", sessions: ids, projects: [
            Project(projectId: "github.com/acme/herder", name: "herder", paths: [], defaultPermissionMode: nil,
                    defaultAccount: nil, setupCommand: nil),
        ])
        for index in studio.sessions.indices {
            studio.sessions[index].projectId = "github.com/acme/herder"
            if index > 0 { studio.sessions[index].parent = lead.sessionId }
        }
        fleet.setMachinesForTesting([studio])

        var script = Script(lead.sessionId, host: "studio")
        func item(_ id: String, _ body: ItemBody) -> EventBody {
            .itemAdded(item: Item(agentMessage: nil, parentCallId: nil, id: id, turnId: "t1", body: body))
        }
        var bodies: [EventBody] = [
            created(task: "Ship 0.29", branch: "herder/ship"), .turnStarted(turnId: "t1"),
            item("u", .userMessage(text: "Ship 0.29: split the work across agents and tell me when it's ready.", attachments: [])),
            item("a", .assistantMessage(text: "I started five agents, one for each part of the release.")),
        ]
        bodies += children.map { child -> EventBody in .childSpawned(childSessionId: child.id, hostId: nil, task: child.task) }
        bodies += [.turnCompleted(turnId: "t1", usage: nil), .sessionStatusChanged(status: .idle, retryAt: nil)]
        // The changelog's first report comes first; its second, after the reconnect test's.
        let order = [(1, 0), (0, 0), (1, 1), (2, 0), (3, 0)]
        bodies += order.map { at -> EventBody in
            let (child, pass) = at
            return .childReported(childSessionId: children[child].id, turnId: "c\(pass + 1)",
                                  summary: children[child].reports[pass])
        }
        fleet.applyForTesting(SessionUpdate(events: bodies.map { script.event($0) }, streaming: []), to: lead)

        for (index, child) in children.enumerated() {
            var script = Script(child.id, host: "studio")
            var events = [script.event(created(task: child.task, parent: lead.sessionId, branch: "herder/\(index)"))]
            for pass in child.reports.indices {
                events.append(script.event(.turnStarted(turnId: "c\(pass + 1)")))
                events.append(script.event(.turnCompleted(turnId: "c\(pass + 1)", usage: nil)))
                events.append(script.event(.sessionStatusChanged(status: .idle, retryAt: nil)))
            }
            if child.reports.isEmpty {
                events.append(script.event(.turnStarted(turnId: "c1")))
                events.append(script.event(.approvalRequested(
                    approvalId: "a", turnId: "c1", toolCallId: "i",
                    summary: "Bash: xcodebuild test -scheme Herder -destination 'platform=iOS Simulator,name=iPhone 17'",
                    routedTo: .user, reason: nil, secret: nil, secretRequest: nil)))
            }
            fleet.applyForTesting(SessionUpdate(events: events, streaming: []), to: script.key)
        }
        // The lists rebuild a moment after the sessions change.
        try await Task.sleep(for: .milliseconds(300))
        return fleet
    }

    func shoot(_ content: some View, size: CGSize, named name: String) async throws {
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
