#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws Remote access in light and dark: the Hub tab's row; the page with all set up (the hub
/// public behind a front-door login, Tailscale on two machines, the router's VPN seen yesterday,
/// a WireGuard config imported, the hub's WireGuard on, its Cloudflare tunnel up and relay
/// failed) at the Mac's and an iPhone's width, closed and with a row open; with nothing set up;
/// each option offered to its owner; the narrowest iPhone with large text; the public
/// addresses; and the confirmations of the removals. Attaches each; with
/// `HERDER_SCREENSHOT_DIR` set, also writes them there as `remote-access-<screen>[-light].png`.
@MainActor @Suite(.serialized) struct RemoteAccessScreenshotTests {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    /// Away from home: connected to the hub through its tunnel, trash-can-01 over Tailscale,
    /// work-mbp with a Tailscale address too; the router's VPN worked yesterday.
    private var working: FleetReach {
        var machines = remoteFleet(now: now)
        machines[3].address = "wss://hub.example.com"
        machines[0].addresses = ["172.20.10.5:7447", "100.101.1.2:7447"]
        machines[0].address = "hub://h-hub"
        machines[3].frontDoors = [FrontDoor(address: "wss://hub.example.com", expiresAt: "2096-10-02T07:06:40Z",
                                            signIn: false)]
        var options = RemoteOptions(hub: "h-hub", owner: true, tunnels: [homeTunnel(up: true)])
        options.read(remoteOffer())
        return FleetReach(machines: machines, seen: ["vpn:172.20.40.0/24": now.addingTimeInterval(-86400),
                                                       "vpn:172.20.10.0/24": now.addingTimeInterval(-86400)],
                            options: options, now: now)
    }

    /// Each machine's route in use and round trip, work-mbp pinned to the hub's tunnel.
    private var routes: [MachineRoutes] {
        var machines = remoteFleet(now: now)
        machines[3].address = "wss://hub.example.com"
        machines[0].addresses = ["172.20.10.5:7447", "100.101.1.2:7447", "hub://h-hub"]
        machines[0].address = "hub://h-hub"
        machines[0].pinnedAddress = "hub://h-hub"
        return machines.map { MachineRoutes($0, among: machines) }
    }

    /// Machines on the home network only, and no hub.
    private var nothing: FleetReach {
        let machines = Array(sampleFleetMachines(now: now).prefix(3)).map { machine in
            var machine = machine
            machine.addresses = ["172.20.40.\(machine.name.count):7447"]
            machine.address = machine.addresses.first
            return machine
        }
        return FleetReach(machines: machines, now: now)
    }

    /// At home with a hub this device owns and nothing of herder's set up yet: each option's
    /// set-up offered.
    private var offers: FleetReach {
        var machines = remoteFleet(now: now)
        machines[3].addresses = ["172.20.40.200:7448"]
        var options = RemoteOptions(hub: "h-hub", owner: true)
        options.answered = true
        return FleetReach(machines: machines, options: options, now: now)
    }

    @Test func drawsTheHubTabsRow() async throws {
        try await shoot(RemoteAccessSection(access: working) {}.padding(16), size: CGSize(width: 390, height: 110),
                        named: "remote-access-hub-iphone.png")
        try await shoot(RemoteAccessSection(access: nothing) {}.padding(16), size: CGSize(width: 390, height: 110),
                        named: "remote-access-hub-none-iphone.png")
    }

    /// The page with all set up and every row closed, at the Mac's and an iPhone's width.
    @Test func drawsThePage() async throws {
        try await shoot(RemoteAccessView(access: working, machines: routes) { _ in },
                        size: CGSize(width: 1040, height: 900), named: "remote-access-mac.png")
        try await shoot(RemoteAccessView(access: working, machines: routes) { _ in },
                        size: CGSize(width: 390, height: 1000), named: "remote-access-iphone.png")
    }

    /// Each way in that has something to show, opened.
    @Test(arguments: [WayIn.cloudflare, .ownVpn, .publicAddress, .tailscale, .hubWireGuard])
    func drawsAWayInOpened(_ way: WayIn) async throws {
        try await shoot(RemoteAccessView(access: working, machines: routes, open: way) { _ in },
                        size: CGSize(width: 1040, height: 1100), named: "remote-access-\(way)-mac.png")
        try await shoot(RemoteAccessView(access: working, machines: routes, open: way) { _ in },
                        size: CGSize(width: 390, height: 1300), named: "remote-access-\(way)-iphone.png")
    }

    /// A machine's routes opened, to rank or pin.
    @Test func drawsAMachinesRoutes() async throws {
        let list = SettingsGroup { MachineRoutesList(machines: routes, actions: RemoteActions(), open: "h-mbp") }
            .padding(16)
        try await shoot(list, size: CGSize(width: 390, height: 520), named: "remote-access-machine-iphone.png")
    }

    /// A UniFi config with a long name and endpoint, unused while a machine stays on
    /// Tailscale, and the import form with a long config pasted.
    private var longConfig: FleetReach {
        var machines = remoteFleet(now: now)
        machines[1].addresses = ["trash-can-01.tail.ts.net:7447", "wg://home-udm-pro-max/172.20.40.9:7447"]
        let tunnel = RemoteOptions.Tunnel(id: "home-udm-pro-max", name: "Home UniFi Dream Machine Pro Max VPN",
                                          endpoint: "a-very-long-dynamic-dns-name.home.example.net:51821",
                                          allowedIps: ["0.0.0.0/0", "::/0"], up: false)
        return FleetReach(machines: machines, options: RemoteOptions(tunnels: [tunnel]), now: now)
    }

    private static let pasted = """
        [Interface]
        PrivateKey = yAnz5TF+lXXJte14tji3zlMNq+hd2rYUIgJBgB3fBmk=
        Address = 192.168.3.2/32
        [Peer]
        PublicKey = xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=
        Endpoint = a-very-long-dynamic-dns-name.home.example.net:51821
        AllowedIPs = 0.0.0.0/0, ::/0
        """

    /// The narrowest iPhone, 320 points, with large text: nothing runs off the sides.
    @Test func fitsTheNarrowestIPhoneWithALongConfig() async throws {
        let form = SettingsGroup {
            OwnVpnFacts(access: longConfig, actions: RemoteActions(), importing: .constant(true), config: Self.pasted)
                .padding(Theme.cellPadding)
        }
        .dynamicTypeSize(.accessibility1)
        let width = NSHostingController(rootView: form).sizeThatFits(in: CGSize(width: 320, height: 4000)).width
        #expect(width <= 320)
        let rows = SettingsGroup { MachineRoutesList(machines: routes, actions: RemoteActions(), open: "h-mbp") }
            .dynamicTypeSize(.accessibility1)
        #expect(NSHostingController(rootView: rows).sizeThatFits(in: CGSize(width: 320, height: 4000)).width <= 320)
        try await shoot(RemoteAccessView(access: longConfig, machines: routes, open: .ownVpn) { _ in }
            .dynamicTypeSize(.accessibility1),
                        size: CGSize(width: 320, height: 1500), named: "remote-access-your-wireguard-se.png")
        try await shoot(form.padding(16), size: CGSize(width: 320, height: 900), named: "remote-access-import-se.png")
    }

    /// Nothing set up: the page's one primary action imports a config; pressed, the form opens
    /// in its row.
    @Test func drawsNothingSetUp() async throws {
        try await shoot(RemoteAccessView(access: nothing) { _ in }, size: CGSize(width: 390, height: 760),
                        named: "remote-access-none-iphone.png")
        try await shoot(RemoteAccessView(access: nothing) { _ in }, size: CGSize(width: 1040, height: 700),
                        named: "remote-access-none-mac.png")
        try await shoot(RemoteAccessView(access: nothing, open: .ownVpn, importing: true) { _ in },
                        size: CGSize(width: 390, height: 900), named: "remote-access-import-iphone.png")
    }

    /// A hub this device owns with nothing of herder's set up: the hub's WireGuard and
    /// Cloudflare offered.
    @Test func drawsTheOptionsOfferedToAnOwner() async throws {
        try await shoot(RemoteAccessView(access: offers, open: .hubWireGuard) { _ in }, size: CGSize(width: 390, height: 1100),
                        named: "remote-access-offers-hub-wireguard-iphone.png")
        try await shoot(RemoteAccessView(access: offers, open: .cloudflare) { _ in }, size: CGSize(width: 390, height: 1000),
                        named: "remote-access-offers-cloudflare-iphone.png")
    }

    /// The hub could not say what it sets up: a warning with its fix, and the rows it runs
    /// saying so.
    @Test func drawsAHubThatCouldNotSay() async throws {
        var reach = offers
        reach.options.answered = false
        reach.options.problem = "The hub’s herder is too old for this. Update it from Hub › Updates."
        try await shoot(RemoteAccessView(access: reach) { _ in }, size: CGSize(width: 390, height: 900),
                        named: "remote-access-problem-iphone.png")
    }

    @Test func drawsThePublicAddresses() async throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        let machine = sampleFleetMachines(now: now)[1]
        let section = PublicAddressesSection(fleet: fleet, machine: machine,
                                             addresses: ["home.example.net:7447", "wss://hub.example.com"])
            .padding(24)
        try await shoot(section, size: CGSize(width: 720, height: 320), named: "remote-access-public-addresses.png")
    }

    /// Each removal on these pages, as its confirmation states it, at a sheet's width and, with
    /// long names, an iPhone's.
    @Test func drawsTheRemovals() async throws {
        let config = OwnVpnFacts.removal(of: homeTunnel(), carried: ["trash-can-01"]) { nil }
        try await shoot(DestructiveConfirmation(action: config), size: CGSize(width: 480, height: 560),
                        named: "remote-access-remove-config.png")
        let wireGuard = HubWireGuardFacts.turningOff("home.example.net:51820", on: "herder-hub-0") { nil }
        try await shoot(DestructiveConfirmation(action: wireGuard), size: CGSize(width: 480, height: 620),
                        named: "remote-access-turn-off-wireguard.png")
        let long = OwnVpnFacts.removal(of: longConfig.options.tunnels[0],
                                       carried: ["trash-can-01-in-the-garage", "work-macbook-pro-16-inch"]) { nil }
        try await shoot(DestructiveConfirmation(action: long), size: CGSize(width: 390, height: 760),
                        named: "remote-access-remove-config-long-iphone.png")
        let longHub = HubWireGuardFacts.turningOff("a-very-long-dynamic-dns-name.home.example.net:51820",
                                                   on: "herder-hub-in-the-basement-rack") { nil }
        try await shoot(DestructiveConfirmation(action: longHub), size: CGSize(width: 390, height: 820),
                        named: "remote-access-turn-off-wireguard-long-iphone.png")
    }

    /// Every machine, the hub and the config with a long name, at an iPhone's width: names cut
    /// at their end on one line, nothing wraps under a value or runs off the side.
    @Test func drawsLongNamesAtIPhoneWidth() async throws {
        let long = ["work-macbook-pro-16-inch-2024", "trash-can-01-in-the-garage-closet",
                    "draugelis-living-room-mini", "herder-hub-in-the-basement-rack"]
        func renamed(_ machines: [Machine]) -> [Machine] {
            machines.enumerated().map { index, machine in
                var machine = machine
                if index < long.count { machine.name = long[index] }
                return machine
            }
        }
        var machines = remoteFleet(now: now)
        machines[3].address = "wss://hub.example.com"
        machines[0].addresses = ["172.20.10.5:7447", "100.101.1.2:7447", "hub://h-hub"]
        machines[0].address = "hub://h-hub"
        machines[0].pinnedAddress = "hub://h-hub"
        machines = renamed(machines)
        let routes = machines.map { MachineRoutes($0, among: machines) }
        let config = longConfig.options.tunnels[0]
        var options = RemoteOptions(hub: "h-hub", owner: true, tunnels: [
            RemoteOptions.Tunnel(id: config.id, name: config.name, endpoint: config.endpoint,
                                 allowedIps: config.allowedIps, up: true),
        ])
        options.read(remoteOffer())
        let reach = FleetReach(machines: machines, options: options, now: now)
        for way in [WayIn.ownVpn, .hubWireGuard, .cloudflare, .publicAddress] {
            try await shoot(RemoteAccessView(access: reach, machines: routes, open: way) { _ in },
                            size: CGSize(width: 390, height: 1300), named: "remote-access-long-\(way)-iphone.png")
        }
    }

    private func shoot(_ content: some View, size: CGSize, named name: String) async throws {
        try await shoot(content, size: size, named: name, scheme: .dark)
        try await shoot(content, size: size, named: name.replacingOccurrences(of: ".png", with: "-light.png"),
                        scheme: .light)
    }

    private func shoot(_ content: some View, size: CGSize, named name: String, scheme: ColorScheme) async throws {
        let view = content
            .frame(width: size.width, height: size.height, alignment: .topLeading)
            .background(Theme.canvas)
            .environment(\.colorScheme, scheme)
            .environment(\.forcedColorScheme, nil)
            // An iPhone's width draws the touch layout, as the iPhone does; a sheet's 480 is the Mac's.
            .environment(\.touchLayout, size.width <= 430)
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
