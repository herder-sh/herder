#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws a session and its surroundings on the Mac, in the dark and the light appearance: a task
/// with two turns, a linked PR and two agents that reported, with the inspector's Events beside
/// it; the inspector's Stats; and one of the agents, under its banner back to the task. Attaches
/// each; with `HERDER_SCREENSHOT_DIR` set, also writes them there as `session-*.png`.
@MainActor @Suite(.serialized) struct SessionScreenshotTests {
    @Test(arguments: [ColorScheme.dark, .light])
    func drawsTheSessionWithItsEvents(_ scheme: ColorScheme) async throws {
        let fleet = try await sampleFleet()
        try await shoot(fleet, key: Self.task, inspector: 0, scheme: scheme, named: "session-events")
    }

    @Test(arguments: [ColorScheme.dark, .light])
    func drawsTheSessionWithItsStats(_ scheme: ColorScheme) async throws {
        let fleet = try await sampleFleet()
        try await shoot(fleet, key: Self.task, inspector: 1, scheme: scheme, named: "session-stats")
    }

    @Test(arguments: [ColorScheme.dark, .light])
    func drawsAnAgentUnderItsBanner(_ scheme: ColorScheme) async throws {
        let fleet = try await sampleFleet()
        try await shoot(fleet, key: Self.agent, inspector: nil, scheme: scheme, named: "session-agent")
    }

    static let task = SessionKey(hostId: "studio", sessionId: "01K00000000000000000000001")
    static let agent = SessionKey(hostId: "studio", sessionId: "01K00000000000000000000002")
    static let other = SessionKey(hostId: "studio", sessionId: "01K00000000000000000000003")

    private func shoot(_ fleet: Fleet, key: SessionKey, inspector tab: Int?, scheme: ColorScheme,
                       named name: String) async throws {
        // Its own store, not the standard defaults: the suites run side by side, and another's
        // session would open with this one's inspector beside it.
        let suite = "SessionScreenshotTests-\(UUID().uuidString)"
        let defaults = try #require(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        defaults.set(tab != nil, forKey: "inspectorShown")
        defaults.set(tab ?? 0, forKey: "inspectorTab")
        let view = NavigationStack { SessionView(fleet: fleet, key: key) }
            .defaultAppStorage(defaults)
            .environment(\.colorScheme, scheme)
            .environment(\.forcedColorScheme, nil)
        let host = NSHostingView(rootView: view)
        host.appearance = NSAppearance(named: scheme == .dark ? .darkAqua : .aqua)
        host.frame = NSRect(x: 0, y: 0, width: 1240, height: 860)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        for _ in 0..<8 {
            host.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(100))
        }
        let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        let png = try #require(rep.representation(using: .png, properties: [:]))
        let file = "\(name)-\(scheme == .dark ? "dark" : "light").png"
        Attachment.record(png, named: file)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(file))
        }
    }

    private func message(_ body: ItemBody, turn: TurnId) -> EventBody {
        .itemAdded(item: Item(agentMessage: nil, parentCallId: nil, id: UUID().uuidString, turnId: turn, body: body))
    }

    /// studio, owned, with the task and its two agents in one project.
    private func sampleFleet() async throws -> Fleet {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        let api = "github.com/acme/api"
        let project = Project(projectId: api, name: "api", paths: [], defaultPermissionMode: nil, defaultAccount: nil,
                              setupCommand: nil)
        var studio = machine("studio", name: "studio", sessions: [Self.task, Self.agent, Self.other].map(\.sessionId),
                             projects: [project])
        for index in studio.sessions.indices { studio.sessions[index].projectId = api }
        studio.sessions[1].parent = Self.task.sessionId
        studio.sessions[2].parent = Self.task.sessionId
        studio.quality.lastRttMs = 24
        fleet.setMachinesForTesting([studio])

        var task = Script(Self.task.sessionId, host: "studio")
        let pr = PullRequest(number: 214, url: "https://github.com/acme/api/pull/214", title: "Retry webhooks with backoff",
                             headBranch: "herder/webhook-retries", state: .open, ci: .passing, review: .none,
                             mergeable: .clean)
        let taskEvents: [EventBody] = [
            created(branch: "herder/webhook-retries"),
            .titleChanged(title: "Audit webhook retries", source: .auto),
            .turnStarted(turnId: "t1"),
            message(.userMessage(text: "Audit how we retry failed webhooks and fix what is wrong.", attachments: []), turn: "t1"),
            message(.toolCall(name: "Grep", input: #"{"pattern":"retry"}"#), turn: "t1"),
            message(.toolResult(callId: "a", output: "12 files", isError: false), turn: "t1"),
            message(.toolCall(name: "Read", input: #"{"file_path":"src/webhooks/deliver.rs"}"#), turn: "t1"),
            message(.toolResult(callId: "b", output: "ok", isError: false), turn: "t1"),
            .childSpawned(childSessionId: Self.agent.sessionId, hostId: nil, task: "Review the retry backoff"),
            .childSpawned(childSessionId: Self.other.sessionId, hostId: nil, task: "Write tests for dead letters"),
            .childReported(childSessionId: Self.agent.sessionId, turnId: "c1",
                           summary: "## Backoff\n\nRetries fire at a fixed 5 s, so a down endpoint gets hammered.\n- Use exponential backoff with jitter\n- Cap at 10 attempts"),
            .childReported(childSessionId: Self.other.sessionId, turnId: "c1",
                           summary: "Added 6 tests for the dead-letter queue. All pass."),
            message(.assistantMessage(text: "Retries used a fixed 5 second delay and never gave up. I switched them to exponential backoff with jitter, capped at 10 attempts, and dead-letter the rest. Opened #214."), turn: "t1"),
            .prLinked(pr: pr),
            .turnCompleted(turnId: "t1", usage: nil),
            .turnStarted(turnId: "t2"),
            message(.userMessage(text: "Also log each retry with the attempt number.", attachments: []), turn: "t2"),
            message(.toolCall(name: "Edit", input: #"{"file_path":"src/webhooks/deliver.rs"}"#), turn: "t2"),
            message(.toolResult(callId: "c", output: "ok", isError: false), turn: "t2"),
            message(.assistantMessage(text: "Each retry now logs `attempt`, `delay_ms` and the endpoint. Pushed to #214."), turn: "t2"),
            .turnCompleted(turnId: "t2", usage: nil),
            .sessionStatusChanged(status: .idle, retryAt: nil),
        ]
        fleet.applyForTesting(SessionUpdate(events: taskEvents.map { task.event($0) }, streaming: []), to: task.key)

        for (key, title, reply) in [
            (Self.agent, "Review the retry backoff", "Retries fire at a fixed 5 s. Use exponential backoff with jitter."),
            (Self.other, "Write tests for dead letters", "Added 6 tests for the dead-letter queue. All pass."),
        ] {
            var script = Script(key.sessionId, host: "studio")
            let events: [EventBody] = [
                created(task: title, parent: Self.task.sessionId, branch: "herder/webhook-retries"),
                .titleChanged(title: title, source: .auto),
                .turnStarted(turnId: "c1"),
                message(.userMessage(text: title, attachments: []), turn: "c1"),
                message(.assistantMessage(text: reply), turn: "c1"),
                .turnCompleted(turnId: "c1", usage: nil),
                .sessionStatusChanged(status: .idle, retryAt: nil),
            ]
            fleet.applyForTesting(SessionUpdate(events: events.map { script.event($0) }, streaming: []), to: script.key)
        }
        // The lists rebuild a moment after the sessions change.
        try await Task.sleep(for: .milliseconds(300))
        return fleet
    }
}
#endif
