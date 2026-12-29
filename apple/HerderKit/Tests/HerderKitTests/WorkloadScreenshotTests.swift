#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws machine workload (docs/specs/machine-workload.md) at a Mac's and an iPhone's width, in
/// dark and light: the Machines list with an overloaded machine (load 50 on 24 cores, 9 GB of
/// disk left, three agents), a calm one, one whose daemon sends no stats and one offline with
/// its last known figures; and the pages of the overloaded and the offline one. With
/// `HERDER_SCREENSHOT_DIR` set, also writes them there as
/// `workload-{machines,overloaded,offline}-{mac,iphone}[-light].png`.
@MainActor struct WorkloadScreenshotTests {
    @Test func drawsTheMachinesList() async throws {
        let fleet = try await sampleFleet()
        try await shoot(MachinesView(fleet: fleet, sheet: .constant(nil)).padding(24), named: "workload-machines",
                        height: 460, iphoneHeight: 720)
    }

    @Test func drawsAnOverloadedMachinesPage() async throws {
        let fleet = try await sampleFleet()
        try await shoot(MachinePage(fleet: fleet, hostId: "trash", sheet: .constant(nil)), named: "workload-overloaded",
                        height: 1200, iphoneHeight: 1500)
    }

    @Test func drawsAnOfflineMachinesLastKnownWorkload() async throws {
        let fleet = try await sampleFleet()
        try await shoot(MachinePage(fleet: fleet, hostId: "air", sheet: .constant(nil)), named: "workload-offline",
                        height: 900, iphoneHeight: 1200)
    }

    private func sampleFleet() async throws -> Fleet {
        let fleet = try Fleet.demo()
        // The demo's own first lists arrive first, so they do not replace these machines.
        try await Task.sleep(for: .milliseconds(300))
        let now = Date.now
        let project = "github.com/acme/herder"
        let projects = [Project(projectId: project, name: "herder", paths: [], defaultPermissionMode: nil,
                                defaultAccount: nil, setupCommand: nil)]
        func host(_ id: HostId, _ name: String, online: Bool = true, seen: Date = now, stats: HostStats?) -> FleetHost {
            FleetHost(hostId: id, hostName: name, online: online, lastSeen: seen.ISO8601Format(), stats: stats)
        }
        let offline = now.addingTimeInterval(-2 * 3600)
        var hub = machine("hub", name: "herder-hub-0", sessions: [], hosts: [
            host("trash", "trash-can-01", stats: workloadStats(
                cores: 24, cpu: 97.6, load: (50.3, 48.1, 41.7), memory: (61.26, 64), swap: (14.2, 16), disk: (9, 1843),
                uptime: 41 * 86_400, warnings: [.load, .swap, .disk])),
            host("mbp", "work-mbp", stats: workloadStats(cores: 10, cpu: 34.4, load: (2.1, 1.8, 1.5))),
            host("old", "old-box", stats: nil),
            host("air", "macbook-air", online: false, seen: offline, stats: workloadStats(
                cores: 8, cpu: 22, load: (3.2, 2.9, 2.4), memory: (7.4, 8), swap: (3.1, 0), disk: (4.2, 228),
                uptime: 6 * 86_400, warnings: [.disk], sampledAt: offline)),
        ])
        hub.addresses = ["127.0.0.1:58783"]
        func box(_ id: HostId, _ name: String, _ sessions: [(String, String, Provider)],
                 connection: ConnectionState = .connected) -> Machine {
            var box = machine(id, name: name, sessions: sessions.map(\.0), projects: projects,
                              accounts: [Account(accountId: "main", provider: "claude", label: "work", configDir: nil,
                                                 email: nil, usage: [])],
                              connection: connection)
            for (index, session) in sessions.enumerated() {
                box.sessions[index].status = .running
                box.sessions[index].title = session.1
                box.sessions[index].projectId = project
            }
            box.address = "\(name).tailnet.ts.net:7447"
            return box
        }
        let trashSessions: [(String, String, Provider)] = [
            ("01T1", "Fix the flaky reconnect test", "claude"),
            ("01T2", "Port the hub's usage page to the web", "codex"),
            ("01T3", "Bump boringtun and rerun the tunnel tests", "claude"),
        ]
        let machines = [
            box("trash", "trash-can-01", trashSessions),
            box("mbp", "work-mbp", [("01M1", "Write the 0.30 release notes", "claude")]),
            box("old", "old-box", [("01O1", "Nightly dependency audit", "claude"), ("01O2", "Triage new issues", "claude")]),
            box("air", "macbook-air", [], connection: .disconnected(error: "no answer in 10s")),
            hub,
        ]
        fleet.setMachinesForTesting(machines)
        // Their own events say when each turn on trash-can-01 started, and on which provider.
        for (index, session) in trashSessions.enumerated() {
            let key = SessionKey(hostId: "trash", sessionId: session.0)
            let ago: [TimeInterval] = [47 * 60 + 12, 8 * 60 + 40, 95]
            let at = now.addingTimeInterval(-ago[index]).ISO8601Format()
            let created = EventBody.sessionCreated(
                repo: "/src/herder", worktree: "/wt/herder", branch: "herder/x", provider: session.2,
                accountId: "main", model: "default", permissionMode: .ask, parent: nil, parentHost: nil,
                task: nil, failoverPin: nil, chat: false, origin: nil, personalAgent: nil, scheduleRun: nil)
            let titled = EventBody.titleChanged(title: session.1, source: .auto)
            let bodies: [EventBody] = [created, titled, .sessionStatusChanged(status: .running, retryAt: nil), .turnStarted(turnId: "t1")]
            var events: [Event] = []
            for (seq, body) in bodies.enumerated() {
                events.append(Event(sessionId: session.0, seq: UInt64(seq + 1), at: at, by: nil, body: body))
            }
            fleet.applyForTesting(SessionUpdate(events: events, streaming: []), to: key)
        }
        let rebuilt = await eventually { fleet.lists.working["trash"]?.allSatisfy { $0.since != nil } == true }
        try #require(rebuilt)
        return fleet
    }

    /// Draws `view` at a Mac's width and, in the touch layout, at an iPhone's, each dark and light.
    private func shoot(_ view: some View, named name: String, height: CGFloat, iphoneHeight: CGFloat) async throws {
        for scheme in [ColorScheme.dark, .light] {
            let suffix = scheme == .dark ? "" : "-light"
            try await shoot(view, scheme: scheme, touch: false, size: CGSize(width: 1040, height: height),
                            named: "\(name)-mac\(suffix).png")
            try await shoot(view, scheme: scheme, touch: true, size: CGSize(width: 393, height: iphoneHeight),
                            named: "\(name)-iphone\(suffix).png")
        }
    }

    private func shoot(_ content: some View, scheme: ColorScheme, touch: Bool, size: CGSize,
                       named name: String) async throws {
        let view = content
            .environment(\.touchLayout, touch)
            .frame(width: size.width, height: size.height, alignment: .top)
            .background(Theme.canvas)
            .environment(\.colorScheme, scheme)
            .environment(\.forcedColorScheme, nil)
        let host = NSHostingView(rootView: view)
        host.appearance = NSAppearance(named: scheme == .dark ? .darkAqua : .aqua)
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
