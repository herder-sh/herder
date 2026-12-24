import Herder
import SwiftUI

/// A section of the Hub area, as its tabs name them: one place for what the hub holds. The web
/// and Linux apps have the same four, in this order.
enum HubSection: CaseIterable, Hashable, Sendable {
    case overview, devices, machines, providers

    var title: String {
        switch self {
        case .overview: "Overview"
        case .devices: "Devices"
        case .machines: "Machines"
        case .providers: "Providers"
        }
    }

    /// Its mark, as Overview lists it.
    var symbol: String {
        switch self {
        case .overview: Switcher.hubSymbol
        case .devices: "laptopcomputer.and.iphone"
        case .machines: Switcher.machinesSymbol
        case .providers: Switcher.providersSymbol
        }
    }

    /// What the back button over a page opened from it says: "Hub" for Overview, else its name.
    var crumb: String { self == .overview ? "Hub" : title }

    /// The section of the Hub area a page belongs in, wherever it opens from: a machine's under
    /// Machines, an account's under Providers, a hub's and its remote access under Overview.
    /// Nil for the rest, which open over the section shown.
    static func home(of page: Page) -> HubSection? {
        switch page {
        case .machine, .people: .machines
        case .account: .providers
        case .hub, .remoteAccess: .overview
        default: nil
        }
    }
}

/// The Hub area's tabs, over the section shown.
struct HubTabs: View {
    @Binding var section: HubSection

    var body: some View {
        Picker("Hub", selection: $section) {
            ForEach(HubSection.allCases, id: \.self) { section in
                Text(section.title).tag(section)
            }
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        #if os(macOS)
        .fixedSize()
        #endif
        .accessibilityIdentifier("hub-area-tabs")
    }
}

/// A section's page: Overview, your devices, the machines or the providers.
struct HubSectionPage: View {
    let fleet: Fleet
    let people: FleetPeople
    @Binding var sheet: AppSheet?
    @Binding var section: HubSection
    /// On the iPhone's tab, where Overview leads to Skills and Integrations (`HubView`).
    var showsSections = false

    var body: some View {
        switch section {
        case .overview:
            HubView(fleet: fleet, people: people, sheet: $sheet, showsSections: showsSections) { section = $0 }
        case .devices:
            HubDevices(fleet: fleet, people: people, sheet: $sheet)
        case .machines:
            ScrollView {
                MachinesView(fleet: fleet, sheet: $sheet).pageColumn(width: .infinity)
            }
            .background(.ground)
            .refreshable { fleet.wake() }
        case .providers:
            ProvidersView(fleet: fleet, sheet: $sheet)
        }
    }
}

/// The Hub tab on iPhone: the section's tabs under the title, over its page. Overview and
/// Providers bring their own buttons to the bar; Devices and Machines get Add here.
struct HubArea: View {
    let fleet: Fleet
    let people: FleetPeople
    @Binding var sheet: AppSheet?
    @Binding var section: HubSection

    var body: some View {
        HubSectionPage(fleet: fleet, people: people, sheet: $sheet, section: $section, showsSections: true)
            .safeAreaInset(edge: .top, spacing: 0) {
                HubTabs(section: $section)
                    .padding(.horizontal, Theme.margin)
                    .padding(.vertical, Space.p8)
                    .background(.ground)
            }
            .navigationTitle("Hub")
            .toolbar {
                #if os(iOS)
                if section == .devices || section == .machines {
                    ActivityToolbarButton(fleet: fleet) { sheet = .activity }
                    AddMenu(canShare: fleet.canShare, choices: AddChoice.offered(fleet.machines)) { sheet = $0 }
                }
                #endif
            }
    }
}

/// Hub's Devices: your devices, each with its switch per machine, and Add a device; You's
/// Devices section alone, as the web app's Hub area shows it.
// screen: devices
struct HubDevices: View {
    let fleet: Fleet
    let people: FleetPeople
    @Binding var sheet: AppSheet?

    var body: some View {
        YouPage(fleet: fleet, sheet: $sheet, people: people, devicesOnly: true)
    }
}

/// Overview's way to the other sections: a row each for Devices, Machines and Providers, with
/// how many it holds.
struct HubSectionLinks: View {
    let fleet: Fleet
    /// Nil until the machines list their people: no count of devices is made up before then.
    let directory: Directory?
    let open: (HubSection) -> Void

    var body: some View {
        let machines = fleet.machines
        let hubs = machines.filter(\.isHub).count
        VStack(alignment: .leading, spacing: Space.p8) {
            SectionHeader(Self.heading(hubs: hubs))
            SettingsGroup {
                ForEach(Array(Self.rows(machines: machines, directory: directory).enumerated()), id: \.element.section) { index, row in
                    if index > 0 { RowDivider() }
                    DataRow(title: row.section.title, subtitle: row.summary, open: { open(row.section) }) {
                        Image(systemName: row.section.symbol).foregroundStyle(Theme.secondary).frame(width: 20)
                    } accessories: {
                        EmptyView()
                    }
                    .accessibilityIdentifier("hub-section-\(row.section.title.lowercased())")
                }
            }
        }
    }

    /// "In this hub", "In your hubs" with several, "Everything here" with none.
    nonisolated static func heading(hubs: Int) -> String {
        switch hubs {
        case 0: "Everything here"
        case 1: "In this hub"
        default: "In your hubs"
        }
    }

    /// Each section's row and its line: "2 devices", "4 machines", "3 accounts", or what an
    /// account still needs.
    nonisolated static func rows(machines: [Machine], directory: Directory?) -> [(section: HubSection, summary: String)] {
        let accounts = ProviderAccounts(machines: machines)
        let gaps = SetUpGaps(accounts)
        let logins = accounts.groups.flatMap(\.logins).count
        return [
            (.devices, directory.map { count($0.devices.count, "device") } ?? "Yours, and adding one"),
            (.machines, count(machines.count, "machine")),
            (.providers, gaps.isEmpty ? count(logins, "account") : gaps.title),
        ]
    }

    private nonisolated static func count(_ count: Int, _ noun: String) -> String {
        count == 1 ? "1 \(noun)" : "\(count) \(noun)s"
    }
}
