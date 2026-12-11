import Foundation
import Herder
@testable import HerderKit
import Testing

/// Integrations: the fleet's real bots, Slack and Telegram to install, the rest coming soon, for
/// owners, demo or not.
@MainActor struct IntegrationsTests {
    @Test func theInstalledListIsTheFleetsBotsThenThoseNotManagedFromHere() async {
        let devbox = BotsTests.Machine()
        devbox.bots.append(BotsTests.bot("acme-ops"))
        devbox.states["acme-ops"] = .connected
        let bots = devbox.model()
        await bots.reload()
        let owned = machine("devbox", name: "devbox", sessions: [])
        let shared = machine("shared", name: "shared", sessions: [], role: .member)
        let installed = InstalledBot.all(
            owned: [owned], machines: [owned, shared], bots: ["devbox": bots],
            groups: [BotGroup(hostId: "devbox", botId: "trash-can", kind: .slack, live: [], archived: []),
                     BotGroup(hostId: "shared", botId: "team", kind: .telegram, live: [], archived: [])])
        // By name; a bot the sidebar lists from its conversations and its machine lists too is
        // listed once.
        #expect(installed.map(\.id) == ["devbox/acme-ops", "devbox/trash-can", "shared/team"])
        #expect(installed.map(\.state) == [.connected, .waitingForHub, nil])
        #expect(installed[0].detail == "Slack · devbox · 0 people")
        #expect(installed[0].reason == nil)
        #expect(installed[2].reason == "Only shared’s owners manage its bots.")
        #expect(installed[2].detail == "Only shared’s owners manage its bots.")
        #expect(InstalledBot.all(owned: [], machines: [], bots: [:], groups: []).isEmpty)
    }

    @Test func onlySlackAndTelegramInstallTheRestAreComingSoonWithNoAction() {
        let catalog = Integration.catalog
        #expect(Set(catalog.map(\.id)).count == catalog.count)
        #expect(catalog.compactMap(\.installs) == [.slack, .telegram])
        let soon = catalog.filter { $0.installs == nil }.map(\.name)
        for name in ["GitHub", "Linear", "Jira", "Sentry", "Discord"] {
            #expect(soon.contains(name), "\(name)")
        }
        #expect(Integration.of(.slack)?.name == "Slack")
        #expect(Integration.of(.telegram)?.name == "Telegram")
        #expect(Integration.of(.unknown) == nil)
    }

    /// Every integration draws its company's logo on its brand's colour.
    @Test func everyIntegrationHasItsLogo() {
        for integration in Integration.catalog {
            #expect(IntegrationLogo.picture(integration.logo) != nil, "\(integration.name)")
        }
    }

    @Test func integrationsShowOutsideTheDemoForOwnersOnly() throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        #expect(!fleet.showsIntegrations)
        fleet.setMachinesForTesting([machine("shared", name: "shared", sessions: [], role: .member)])
        #expect(!fleet.showsIntegrations)
        #expect(!Sidebar.sections(fleet).map(\.title).contains("Integrations"))
        #expect(!CompactTab.shown(fleet).contains(.integrations))
        fleet.setMachinesForTesting([machine("shared", name: "shared", sessions: [], role: .member),
                                     machine("devbox", name: "devbox", sessions: [])])
        #expect(fleet.showsIntegrations)
        // Owners find it in the sidebar, after Hub.
        #expect(Sidebar.sections(fleet).map(\.title) == ["Sessions", "Machines", "Providers", "Hub", "Integrations", "Bots"])
        #expect(try Fleet.demo().showsIntegrations)
        #expect(Page.integrations.title(in: fleet) == "Integrations")
        // Its own tab on iPhone, for owners only.
        #expect(CompactTab(.integrations) == .integrations)
        #expect(CompactTab.shown(fleet).contains(.integrations))
    }

    /// Web artifacts are an integration: Integrations lists them for each hub this device
    /// owns, says whether they are on, and opens their settings as a page.
    @Test func integrationsListWebArtifactsOnTheHubsThisDeviceOwns() async throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        let host = FleetHost(hostId: "devbox", hostName: "devbox", online: true, lastSeen: Date.now.ISO8601Format())
        fleet.setMachinesForTesting([
            machine("devbox", name: "devbox", sessions: []),
            machine("h-hub", name: "home-hub", sessions: [], hosts: [host]),
            machine("h-team", name: "team-hub", sessions: [], hosts: [host], role: .member),
        ])
        #expect(fleet.webArtifactHubs.map(\.hostId) == ["h-hub"])
        // With two hubs, the page's title says whose.
        #expect(Page.webArtifacts("h-hub").title(in: fleet) == "Web artifacts · home-hub")

        let hub = FakeWebArtifactsHub()
        let web = hub.model()
        #expect(web.status == "")
        await web.reload()
        #expect(web.status == "On · https://artifacts.example.com")
        hub.settings.enabled = false
        await web.reload()
        #expect(web.status == "Off")
    }

    /// Web artifacts are the hub's: one row, for the hub that serves them, under Installed once
    /// on. A hub whose herder is too old to answer gets no row of its own.
    @Test func webArtifactsAreOneRowForTheHubThatServesThem() async {
        let serves = FakeWebArtifactsHub().model()
        await serves.reload()
        let old = tooOldWebArtifacts()
        await old.reload()
        #expect(old.tooOld)
        #expect(!serves.tooOld)
        let vault = machine("h-hub", name: "herder-vault-0", sessions: [])
        let draugelis = machine("draugelis", name: "draugelis", sessions: [])
        let rows = WebArtifactRows(hubs: [vault, draugelis], web: ["h-hub": serves, "draugelis": old])
        #expect(rows.installed.map(\.hostId) == ["h-hub"])
        #expect(rows.available.isEmpty)
        // One hub listed: its row needs no name.
        #expect(!rows.named)
        // Off, they are there to set up.
        let off = FakeWebArtifactsHub()
        off.settings.enabled = false
        let model = off.model()
        await model.reload()
        let offRows = WebArtifactRows(hubs: [vault, draugelis], web: ["h-hub": model, "draugelis": old])
        #expect(offRows.installed.isEmpty)
        #expect(offRows.available.map(\.hostId) == ["h-hub"])
    }

    /// A page's back button names the page under it, or the section.
    @Test func aPagesBackButtonNamesWhereItGoes() {
        #expect(PageTrail.backTitle(["Integrations", "draugelis"]) == "Integrations")
        #expect(PageTrail.backTitle(["Hub", "You", "Recovery"]) == "You")
    }
}

/// Web artifacts on a hub whose herder is older than this app: it refuses the command.
@MainActor func tooOldWebArtifacts(hub: HostId = "draugelis") -> HubWebArtifacts {
    HubWebArtifacts(hub: hub) { _ in
        throw HerderError.Rejected(info: ErrorInfo(code: .badRequest, message: "unknown variant `get_web_artifacts`"))
    }
}

#if os(macOS)
import AppKit
import SwiftUI

/// Draws Integrations on the demo fleet, whose devbox runs the Slack bots `trash-can` and
/// `acme-ops`: the catalog in the Mac window with the sidebar open and in a narrow one, and
/// `trash-can`'s page opened from it. Attaches each; with `HERDER_SCREENSHOT_DIR` set, also
/// writes them there as `integrations-*.png`.
@MainActor @Suite(.serialized) struct IntegrationsScreenshotTests {
    @Test func drawsTheCatalog() async throws {
        try await shoot(window(), size: CGSize(width: 1432, height: 900), named: "integrations-mac.png")
    }

    @Test func drawsTheCatalogInLightMode() async throws {
        try await shoot(window(), scheme: .light, size: CGSize(width: 1432, height: 900),
                        named: "integrations-mac-light.png")
    }

    @Test func drawsTheCatalogInANarrowWindow() async throws {
        try await shoot(window(), collapsed: true, size: CGSize(width: 900, height: 900),
                        named: "integrations-mac-narrow.png")
    }

    @Test func drawsASlackBotsPage() async throws {
        try await shoot(window(page: .bot(hostId: "devbox", botId: "trash-can")), size: CGSize(width: 1432, height: 1100),
                        named: "integrations-slack-bot-mac.png")
    }

    /// Web artifacts in the catalog, on for a hub this device owns.
    @Test func drawsWebArtifactsInTheCatalog() async throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        // A second hub of the user's whose herder is too old for web artifacts: it gets no row.
        let host = FleetHost(hostId: "devbox", hostName: "devbox", online: true, lastSeen: Date.now.ISO8601Format())
        fleet.setMachinesForTesting(hubLoginFleetMachines().filter(\.isHub)
            + [machine("draugelis", name: "draugelis", sessions: [], hosts: [host])])
        let web = FakeWebArtifactsHub().model()
        await web.reload()
        let old = tooOldWebArtifacts()
        await old.reload()
        for scheme in [ColorScheme.dark, .light] {
            try await shoot(IntegrationsView(fleet: fleet, sheet: .constant(nil), web: ["h-hub": web, "draugelis": old]),
                            scheme: scheme, size: CGSize(width: 900, height: 560),
                            named: "integrations-web-artifacts-mac\(scheme == .light ? "-light" : "").png")
        }
        try await shoot(IntegrationsView(fleet: fleet, sheet: .constant(nil), web: ["h-hub": web, "draugelis": old])
                            .environment(\.touchLayout, true),
                        size: CGSize(width: 390, height: 700), named: "integrations-web-artifacts-iphone.png")
    }

    private func window(page: Page? = nil) throws -> some View {
        let fleet = try Fleet.demo()
        var pages = PageStack()
        if let page { pages.open(page) }
        return DesktopShell(fleet: fleet, sheet: .constant(nil), item: .constant(.integrations), pages: .constant(pages),
                            session: .constant(nil), draft: .constant(nil), people: FleetPeople(fleet: fleet),
                            opened: { _ in }, perform: { _ in })
    }

    private func shoot(_ content: some View, collapsed: Bool = false, scheme: ColorScheme = .dark, size: CGSize,
                       named name: String) async throws {
        UserDefaults.standard.set(collapsed, forKey: "sidebarCollapsed")
        defer { UserDefaults.standard.removeObject(forKey: "sidebarCollapsed") }
        let view = content
            .frame(width: size.width, height: size.height)
            .background(Theme.canvas)
            .environment(\.colorScheme, scheme)
        let host = NSHostingView(rootView: view)
        host.appearance = NSAppearance(named: scheme == .dark ? .darkAqua : .aqua)
        host.frame = NSRect(origin: .zero, size: size)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        // The machines list their bots, then a page shows its index once it has read its sections.
        for _ in 0..<10 {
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
