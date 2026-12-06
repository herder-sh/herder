import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// `remoteFleet` with a second hub: draugelis runs its own, `draugelis-hub`, at home only,
/// next to its daemon, and draugelis syncs to it. This device owns both.
func twoHubFleet(now: Date = .now) -> [Machine] {
    var machines = remoteFleet(now: now)
    for index in machines.indices { machines[index].role = .owner }
    var second = machines[3]
    second.hostId = "h-dr-hub"
    second.name = "draugelis-hub"
    second.addresses = ["192.168.1.20:7448"]
    second.address = "192.168.1.20:7448"
    second.addressHeaders = [:]
    second.hosts = [FleetHost(hostId: "h-dr", hostName: "draugelis", online: true, lastSeen: now.ISO8601Format())]
    second.hub = HubStatus(sessions: 0, events: 0, storageBytes: 0, hosts: [])
    second.sessions = []
    return machines + [second]
}

/// Each hub has its own remote access: a fleet with two reads and sets each through its own.
@MainActor struct TwoHubsRemoteAccessTests {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    private func fleet() throws -> Fleet {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        fleet.setMachinesForTesting(twoHubFleet(now: now))
        return fleet
    }

    /// The reach through each hub is that hub's: its name, its public address or none.
    @Test func fleetReachIsThroughTheHubGiven() {
        let machines = twoHubFleet(now: now)
        let k8s = FleetReach(machines: machines, hub: "h-hub", now: now)
        #expect(k8s.hub.hostId == "h-hub" && k8s.hub.name == "herder-hub-0")
        #expect(k8s.hub.address == "wss://hub.example.com")
        let laptop = FleetReach(machines: machines, hub: "h-dr-hub", now: now)
        #expect(laptop.hub.hostId == "h-dr-hub" && laptop.hub.name == "draugelis-hub")
        #expect(laptop.hub.address == nil && laptop.hub.state == .notSetUp)
        // A machine that is no hub has no hub's reach.
        #expect(FleetReach(machines: machines, hub: "h-mbp", now: now).hub == FleetReach.Hub())
    }

    /// herder's WireGuard on a hub works through that hub's own config only.
    @Test func eachHubsWireGuardCountsItsOwnConfig() {
        let tunnel = RemoteOptions.Tunnel(id: "hub-h-dr-hub", name: "draugelis-hub", endpoint: "draugelis.example.net:51900",
                                          allowedIps: ["10.77.0.0/24"], up: true, hub: "h-dr-hub")
        var laptop = RemoteOptions(hub: "h-dr-hub", owner: true, tunnels: [tunnel])
        laptop.hubWireGuard = "draugelis.example.net:51900"
        laptop.enrolled = true
        #expect(laptop.hubWireGuardState == .working)
        var k8s = RemoteOptions(hub: "h-hub", owner: true, tunnels: [tunnel])
        k8s.hubWireGuard = "home.example.net:51900"
        #expect(k8s.hubWireGuardState == .notSetUp)
    }

    /// Each hub's page reads its own hub: the reach, and the hub the page's actions ask and set.
    @Test func eachHubsReaderIsItsOwn() throws {
        let fleet = try fleet()
        for (hub, name) in [("h-hub", "herder-hub-0"), ("h-dr-hub", "draugelis-hub")] as [(HostId, String)] {
            var read: FleetReach?
            let reader = RemoteAccessReader(fleet: fleet, hub: hub) { access, _ in
                read = access
                return Text(access.summary)
            }
            _ = ImageRenderer(content: reader).cgImage
            let access = try #require(read)
            #expect(access.hub.hostId == hub && access.hub.name == name)
            #expect(access.options.hub == hub && access.options.owner)
        }
    }

    /// With several hubs, a Remote access page names whose it is; with one, it need not.
    @Test func thePageNamesItsHubAmongSeveral() throws {
        let fleet = try fleet()
        #expect(Page.remoteAccess("h-dr-hub").title(in: fleet) == "Remote access · draugelis-hub")
        #expect(Page.remoteAccess("h-hub").title(in: fleet) == "Remote access · herder-hub-0")
        fleet.setMachinesForTesting(remoteFleet(now: now))
        #expect(Page.remoteAccess("h-hub").title(in: fleet) == "Remote access")
        #expect(Page.remoteAccess(nil).title(in: fleet) == "Remote access")
    }
}

#if os(macOS)
import AppKit

/// Draws a fleet with two hubs: the Hub tab's Remote access, a line per hub, at an iPhone's
/// width; draugelis-hub's page with its own Remote access; and its Remote access page on herder's
/// WireGuard, offered to its owner. Attaches each; with `HERDER_SCREENSHOT_DIR` set, also writes
/// them there as `two-hubs-<screen>.png`.
@MainActor @Suite(.serialized) struct TwoHubsScreenshotTests {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    private func fleet() throws -> Fleet {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        fleet.setMachinesForTesting(twoHubFleet(now: now))
        return fleet
    }

    @Test func drawsTheHubTab() async throws {
        let fleet = try fleet()
        let people = FleetPeople { _, _ in .people(people: []) }
        let page = HubView(fleet: fleet, people: people, sheet: .constant(nil), showsSections: true)
        try await shoot(page, size: CGSize(width: 390, height: 1100), named: "two-hubs-hub-iphone.png")
    }

    @Test func drawsAHubsPage() async throws {
        let fleet = try fleet()
        try await shoot(HubPage(fleet: fleet, hub: "h-dr-hub"), size: CGSize(width: 1100, height: 560),
                        named: "two-hubs-hub-page-mac.png")
    }

    @Test func drawsAHubsRemoteAccessPage() async throws {
        let machines = twoHubFleet(now: now)
        var options = RemoteOptions(hub: "h-dr-hub", owner: true)
        options.answered = true
        let access = FleetReach(machines: machines, hub: "h-dr-hub", options: options, now: now)
        let page = RemoteAccessView(access: access, machines: machines.map { MachineRoutes($0, among: machines) },
                                    title: "Remote access · draugelis-hub", open: .hubWireGuard) { _ in }
        try await shoot(page, size: CGSize(width: 1040, height: 1100), named: "two-hubs-remote-access-mac.png")
    }

    private func shoot(_ content: some View, size: CGSize, named name: String) async throws {
        let view = content
            .frame(width: size.width, height: size.height, alignment: .topLeading)
            .background(Theme.canvas)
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
