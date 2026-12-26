import Foundation
import Herder
@testable import HerderKit
import Testing

/// The Hub area: one sidebar entry with Overview, Devices, Machines and Providers, named as
/// the web and Linux apps name them, and every old way to the machines, the providers and your
/// devices landing in its section.
@MainActor struct HubAreaTests {
    @Test func itHasTheWebAndLinuxAppsFourSectionsInTheirOrder() {
        #expect(HubSection.allCases.map(\.title) == ["Overview", "Devices", "Machines", "Providers"])
    }

    @Test func theSidebarHasOneHubEntryAndNoMachinesOrProviders() throws {
        let fleet = try Fleet.demo()
        let sections = Sidebar.sections(fleet)
        // The demo owns its machines, so it lists Integrations, after Hub.
        #expect(sections.map(\.title) == ["Sessions", "Tasks", "Hub", "Integrations", "Bots"])
        #expect(sections.first { $0.title == "Hub" }?.item == .hub(.overview))
    }

    @Test func hubsEntryIsSelectedInEverySection() {
        for section in HubSection.allCases {
            #expect(SidebarItem.hub(section).selects(.hub(.overview)))
        }
        #expect(!SidebarItem.board.selects(.hub(.overview)))
        #expect(!SidebarItem.hub(.machines).selects(.board))
        #expect(SidebarItem.chats.selects(.chats))
    }

    /// Go › Machines and Go › Providers were sections of their own; their menu items and keys
    /// stay, and land in the Hub area.
    @Test func goToMachinesLandsInHubsMachines() throws {
        let fleet = try Fleet.demo()
        #expect(CommandRoute(.go(.machines), fleet: fleet, item: .chats) == .section(.hub(.machines)))
        #expect(CompactTab(AppCommand.Section.machines.item) == .hub)
    }

    @Test func goToProvidersLandsInHubsProviders() throws {
        let fleet = try Fleet.demo()
        #expect(CommandRoute(.go(.providers), fleet: fleet, item: .board) == .section(.hub(.providers)))
        #expect(CompactTab(AppCommand.Section.providers.item) == .hub)
    }

    @Test func goToHubLandsOnOverview() throws {
        let fleet = try Fleet.demo()
        #expect(CommandRoute(.go(.hub), fleet: fleet, item: .board) == .section(.hub(.overview)))
    }

    /// A machine's page opened from the Hub area, as Overview's Needs you or the hub opens one,
    /// opens under Machines, with "‹ Machines" to go back.
    @Test func aMachinesPageOpensUnderMachines() {
        let item = DesktopShell.item(opening: .machine("devbox"), over: .hub(.overview), pages: PageStack())
        #expect(item == .hub(.machines))
        if case .hub(let section) = item { #expect(section.crumb == "Machines") }
        // Its people are the machine's too.
        #expect(DesktopShell.item(opening: .people("devbox"), over: .hub(.overview), pages: PageStack()) == .hub(.machines))
    }

    /// Needs you's Sign in opens a signed-out account's page: under Providers.
    @Test func anAccountsPageOpensUnderProviders() {
        let item = DesktopShell.item(opening: .account(loginId: "claude/work"), over: .hub(.overview), pages: PageStack())
        #expect(item == .hub(.providers))
    }

    @Test func aHubsPageAndRemoteAccessOpenUnderOverview() {
        #expect(DesktopShell.item(opening: .hub("hub", tab: .overview), over: .hub(.machines), pages: PageStack())
            == .hub(.overview))
        #expect(DesktopShell.item(opening: .remoteAccess(nil), over: .hub(.devices), pages: PageStack()) == .hub(.overview))
    }

    /// A machine opened from outside Hub (a session's connection card, Integrations) sits
    /// over Machines, as on the web and Linux; a hub's page over Overview.
    @Test func hubPagesOpenedFromOutsideHubMoveThere() {
        var open = PageStack()
        open.open(.skills)
        #expect(DesktopShell.item(opening: .machine("devbox"), over: .board, pages: PageStack()) == .hub(.machines))
        #expect(DesktopShell.item(opening: .machine("devbox"), over: .chats, pages: open) == .hub(.machines))
        #expect(DesktopShell.item(opening: .machine("devbox"), over: .integrations, pages: PageStack())
            == .hub(.machines))
        #expect(DesktopShell.item(opening: .hub("hub", tab: .overview), over: .integrations, pages: PageStack())
            == .hub(.overview))
    }

    /// Other pages stay where they were opened, as do Hub's pages opened over another page.
    @Test func otherPagesStayWhereTheyOpen() {
        #expect(DesktopShell.item(opening: .skills, over: .board, pages: PageStack()) == .board)
        #expect(DesktopShell.item(opening: .skills, over: .hub(.devices), pages: PageStack()) == .hub(.devices))
        #expect(DesktopShell.item(opening: .you, over: .hub(.devices), pages: PageStack()) == .hub(.devices))
        var open = PageStack()
        open.open(.machine("devbox"))
        #expect(DesktopShell.item(opening: .account(loginId: "claude/work"), over: .hub(.machines), pages: open)
            == .hub(.machines))
    }

    @Test func overviewOpensTheOtherSectionsWithWhatEachHolds() {
        let machines = sampleFleetMachines()
        let rows = HubSectionLinks.rows(machines: machines, directory: Directory.demo(now: .now))
        #expect(rows.map(\.section) == [.devices, .machines, .providers])
        #expect(rows[0].summary == "3 devices")
        #expect(rows[1].summary == "\(machines.count) machines")
        // Until the machines list their people, no count of devices is made up.
        #expect(HubSectionLinks.rows(machines: machines, directory: nil)[0].summary == "Yours, and adding one")
        #expect(HubSectionLinks.heading(hubs: 0) == "Everything here")
        #expect(HubSectionLinks.heading(hubs: 1) == "In this hub")
        #expect(HubSectionLinks.heading(hubs: 2) == "In your hubs")
    }
}
