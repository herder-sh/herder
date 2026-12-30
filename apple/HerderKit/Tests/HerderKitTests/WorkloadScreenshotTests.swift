#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws machine workload (docs/specs/machine-workload.md) at a Mac's and an iPhone's width, in
/// dark and light: the Machines list with an overloaded machine (load 50 on 24 cores, CPU and
/// memory near full, three agents), a calm one, one whose daemon sends no stats and one offline
/// for 12 minutes, each online one with ten minutes of samples; and the pages of the overloaded
/// and the offline one. With `HERDER_SCREENSHOT_DIR` set, also writes them there as
/// `workload-{machines,overloaded,offline}-{mac,iphone}[-light].png`.
@MainActor struct WorkloadScreenshotTests {
    @Test func drawsTheMachinesList() async throws {
        let fleet = try await sampleFleet()
        try await shoot(MachinesView(fleet: fleet, sheet: .constant(nil)), named: "workload-machines",
                        height: 400, iphoneHeight: 440, margin: true)
    }

    @Test func drawsAnOverloadedMachinesPage() async throws {
        let fleet = try await sampleFleet()
        try await shoot(MachinePage(fleet: fleet, hostId: "trash", sheet: .constant(nil)), named: "workload-overloaded",
                        height: 900, iphoneHeight: 1100)
    }

    @Test func drawsAnOfflineMachinesLastKnownWorkload() async throws {
        let fleet = try await sampleFleet()
        try await shoot(MachinePage(fleet: fleet, hostId: "air", sheet: .constant(nil)), named: "workload-offline",
                        height: 640, iphoneHeight: 760)
    }

    /// Ten minutes of samples, one every 15 seconds up to `now`: CPU and memory share by index,
    /// the newest last.
    private static func samples(now: Date, cpu: (Int) -> Double, memory: (Int) -> Double,
                                _ make: (Double, Double, Date) -> HostStats) -> [HostStats] {
        (0..<WorkloadHistory.capacity).map { index in
            make(cpu(index), memory(index), now.addingTimeInterval(-Double(WorkloadHistory.capacity - 1 - index) * 15))
        }
    }

    private func sampleFleet() async throws -> Fleet {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        let now = Date.now
        let project = "github.com/acme/herder"
        let projects = [Project(projectId: project, name: "herder", paths: [], defaultPermissionMode: nil,
                                defaultAccount: nil, setupCommand: nil)]
        func host(_ id: HostId, _ name: String, online: Bool = true, seen: Date = now, stats: HostStats?) -> FleetHost {
            FleetHost(hostId: id, hostName: name, online: online, lastSeen: seen.ISO8601Format(), stats: stats)
        }
        // trash-can-01 overloaded since before the window: CPU in the 90s, memory near full.
        let trash = Self.samples(now: now, cpu: { 93 + 4 * sin(Double($0) / 2.3) + 2 * sin(Double($0) * 1.9) },
                                 memory: { 88 + 2 * sin(Double($0) / 5) + Double($0) / 20 }) { cpu, memory, at in
            workloadStats(cores: 24, cpu: cpu, load: (50.3, 48.1, 41.7), memory: (64 * memory / 100, 64),
                          swap: (14.2, 16), disk: (240, 1843), uptime: 41 * 86_400, warnings: [.load, .swap],
                          sampledAt: at)
        }
        // devbox calm and varied.
        let devbox = Self.samples(now: now, cpu: { 32 + 9 * sin(Double($0) / 3) + 4 * sin(Double($0) * 1.7) },
                                  memory: { 38 + sin(Double($0) / 4) }) { cpu, memory, at in
            workloadStats(cores: 16, cpu: cpu, load: (2.1, 1.8, 1.5), memory: (32 * memory / 100, 32),
                          sampledAt: at)
        }
        let offline = now.addingTimeInterval(-12 * 60)
        var hub = machine("hub", name: "herder-hub-0", sessions: [], hosts: [
            host("trash", "trash-can-01", stats: trash.last),
            host("devbox", "devbox", stats: devbox.last),
            host("mini", "mac-mini", stats: nil),
            host("air", "macbook-air", online: false, seen: offline, stats: workloadStats(
                cores: 8, cpu: 22, load: (3.2, 2.9, 2.4), memory: (7.4, 8), swap: (3.1, 0), disk: (4.2, 228),
                uptime: 6 * 86_400, warnings: [.disk], sampledAt: offline)),
        ])
        hub.addresses = ["127.0.0.1:58783"]
        func box(_ id: HostId, _ name: String, _ sessions: [(String, String, Provider)], address: String,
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
            box.address = address
            return box
        }
        let trashSessions: [(String, String, Provider)] = [
            ("01T1", "Fix the flaky reconnect test", "claude"),
            ("01T2", "Port the hub's usage page to the web", "codex"),
            ("01T3", "Bump boringtun and rerun the tunnel tests", "claude"),
        ]
        let machines = [
            box("trash", "trash-can-01", trashSessions, address: "trash-can-01.tailnet.ts.net:7447"),
            box("devbox", "devbox", [("01D1", "Write the 0.30 release notes", "claude")], address: "192.168.1.20:7447"),
            box("mini", "mac-mini", [("01M1", "Nightly dependency audit", "claude")], address: "192.168.1.30:7447"),
            box("air", "macbook-air", [], address: "macbook-air.tailnet.ts.net:7447",
                connection: .disconnected(error: "no answer in 10s")),
            hub,
        ]
        fleet.setMachinesForTesting(machines)
        // What this app would have kept of ten minutes of the hub's samples.
        for (hostId, samples) in [("trash", trash), ("devbox", devbox)] {
            var history = WorkloadHistory()
            for stats in samples { history.append(stats) }
            fleet.workloadHistory[hostId] = history
        }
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
    /// With `margin`, inside a page's margins: 24 on the Mac, 16 on the iPhone.
    private func shoot(_ view: some View, named name: String, height: CGFloat, iphoneHeight: CGFloat,
                       margin: Bool = false) async throws {
        for scheme in [ColorScheme.dark, .light] {
            let suffix = scheme == .dark ? "" : "-light"
            try await shoot(view.padding(margin ? 24 : 0), scheme: scheme, touch: false,
                            size: CGSize(width: 1040, height: height), named: "\(name)-mac\(suffix).png")
            try await shoot(view.padding(.horizontal, margin ? 16 : 0).padding(.vertical, margin ? 24 : 0),
                            scheme: scheme, touch: true, size: CGSize(width: 393, height: iphoneHeight),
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
