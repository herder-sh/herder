import Herder
import SwiftUI

// Integrations, for the owners of a machine: the fleet's Slack and Telegram bots as what is
// installed, then the catalog. Slack and Telegram install through Add Bot; web artifacts open
// each owned hub's settings; the rest of the catalog is named with its logo and is coming soon
// (docs/integrations.md).

/// An integration of the catalog.
struct Integration: Identifiable, Hashable {
    /// Reverse-DNS, unique in the catalog: `sh.herder.slack`.
    let id: String
    let name: String
    let summary: String
    /// Its logo, by its file in Resources/IntegrationLogos.
    let logo: String
    /// The colour its logo's tile fills, as `0xRRGGBB`.
    let brand: UInt32
    /// The bot it installs as; `nil` for one that is coming soon, which has no action.
    let installs: BotKind?

    static let catalog: [Integration] = [
        Integration(id: "sh.herder.slack", name: "Slack",
                    summary: "Talk to sessions from Slack: DMs, channels and threads, approvals with a tap.",
                    logo: "slack", brand: 0x4A154B, installs: .slack),
        Integration(id: "sh.herder.telegram", name: "Telegram",
                    summary: "A Telegram bot for your sessions, for the phone in your pocket.",
                    logo: "telegram", brand: 0x26A5E4, installs: .telegram),
        Integration(id: "sh.herder.github", name: "GitHub",
                    summary: "Start a session from an issue or a failed check; agents comment on pull requests.",
                    logo: "github", brand: 0x181717, installs: nil),
        Integration(id: "app.linear", name: "Linear",
                    summary: "Assign an issue to herder and a session picks it up.",
                    logo: "linear", brand: 0x5E6AD2, installs: nil),
        Integration(id: "com.atlassian.jira", name: "Jira",
                    summary: "Start sessions from Jira issues and keep their status in step.",
                    logo: "jira", brand: 0x0052CC, installs: nil),
        Integration(id: "io.sentry", name: "Sentry",
                    summary: "Agents look up issues, stack traces and releases while they fix a bug.",
                    logo: "sentry", brand: 0x362D59, installs: nil),
        Integration(id: "sh.herder.discord", name: "Discord",
                    summary: "A Discord bot for your sessions, in the channels you pick.",
                    logo: "discord", brand: 0x5865F2, installs: nil),
        Integration(id: "com.microsoft.playwright", name: "Playwright",
                    summary: "A browser agents drive: open pages, click, take screenshots.",
                    logo: "playwright", brand: 0x2EAD33, installs: nil),
        Integration(id: "com.figma", name: "Figma",
                    summary: "Agents read frames and design tokens to build what was drawn.",
                    logo: "figma", brand: 0xF24E1E, installs: nil),
        Integration(id: "org.postgresql", name: "Postgres",
                    summary: "Read-only SQL against a database you name, for agents that debug data.",
                    logo: "postgresql", brand: 0x4169E1, installs: nil),
        Integration(id: "com.pagerduty", name: "PagerDuty",
                    summary: "An incident opens a session with its alerts and runbook.",
                    logo: "pagerduty", brand: 0x06AC38, installs: nil),
    ]

    /// The integration a bot of `kind` belongs to.
    static func of(_ kind: BotKind) -> Integration? {
        catalog.first { $0.installs == kind }
    }
}

extension Fleet {
    /// Whether this device owns a machine, the only ones who see Integrations: installing one
    /// keeps its tokens on a machine.
    var showsIntegrations: Bool {
        machines.contains { $0.role == .owner }
    }

    /// The hubs whose web artifacts Integrations lists: those this device owns.
    var webArtifactHubs: [Machine] {
        machines.filter { $0.isHub && $0.role == .owner }
    }
}

/// A bot as an installed integration: its kind, name and machine, how its connection stands,
/// and, for one this device can't manage, why (`UnmanagedBot`).
struct InstalledBot: Identifiable, Equatable {
    var id: String { "\(hostId)/\(botId)" }
    let hostId: HostId
    let botId: BotId
    let kind: BotKind
    let name: String
    let machine: String
    let state: BotState?
    /// How many people it answers; `nil` for one this device can't list.
    let people: Int?
    /// Why this device can't manage it; `nil` for one that opens as its page.
    let reason: String?

    /// The bots of `owned`, the machines this device lists bots of, by name; then each of
    /// `groups`, the bots the sidebar lists from their conversations, that this device can't
    /// manage, with why.
    @MainActor static func all(owned: [Machine], machines: [Machine], bots: [HostId: MachineBots],
                               groups: [BotGroup]) -> [InstalledBot] {
        let managed = owned.flatMap { machine in
            (bots[machine.hostId]?.list ?? []).map { bot in
                InstalledBot(hostId: machine.hostId, botId: bot.botId, kind: bot.kind, name: bot.name, machine: machine.name,
                             state: bots[machine.hostId]?.statuses[bot.botId]?.state, people: bot.allow.count, reason: nil)
            }
        }
        .sorted { ($0.name, $0.machine) < ($1.name, $1.machine) }
        let unmanaged = UnmanagedBot.all(groups, machines: machines, bots: bots).map { bot in
            InstalledBot(hostId: bot.hostId, botId: bot.botId, kind: bot.kind, name: bot.name, machine: bot.machine,
                         state: nil, people: nil, reason: bot.reason)
        }
        return managed + unmanaged
    }

    /// "Slack · studio · 2 people", or why this device can't manage it.
    var detail: String {
        if let reason { return reason }
        let people = people.map { $0 == 1 ? "1 person" : "\($0) people" }
        return [kind.label, machine, people].compactMap(\.self).joined(separator: " · ")
    }
}

/// A bot this device can list or not manage from its conversations, with why.
struct UnmanagedBot: Identifiable, Equatable {
    var id: String { "\(hostId)/\(botId)" }
    let hostId: HostId
    let botId: BotId
    let kind: BotKind
    /// Its name, as its machine last listed it, else its id.
    let name: String
    let machine: String
    let reason: String

    /// Each of `groups` whose bot this device does not list: its machine is offline, owned by
    /// someone else or reached only through a hub, or no longer has it. A machine still being
    /// asked, or one that said why it listed none (`BotsNote`), adds none.
    @MainActor static func all(_ groups: [BotGroup], machines: [Machine], bots: [HostId: MachineBots]) -> [UnmanagedBot] {
        groups.compactMap { group in
            let paired = machines.first { $0.hostId == group.hostId && !$0.isHub }
            let name = paired?.name
                ?? machines.lazy.flatMap(\.hosts).first { $0.hostId == group.hostId }?.hostName
                ?? group.hostId
            let reason: String
            if let paired {
                if paired.connection != .connected {
                    reason = "\(name) is offline."
                } else if paired.role != .owner {
                    reason = "Only \(name)’s owners manage its bots."
                } else if case .loaded(let list) = bots[group.hostId]?.bots {
                    guard !list.contains(where: { $0.botId == group.botId }) else { return nil }
                    reason = "\(name) no longer has this bot."
                } else {
                    return nil
                }
            } else {
                reason = "This device reaches \(name) only through a hub; add \(name) to manage its bots."
            }
            return UnmanagedBot(hostId: group.hostId, botId: group.botId, kind: group.kind,
                                name: bots[group.hostId]?.bot(group.botId)?.name ?? group.botId, machine: name, reason: reason)
        }
    }
}

/// An integration's tile: its company's logo, in white on the brand's colour, the same in light
/// and dark mode; for one herder has no logo of, its `symbol` on a plain tile.
struct IntegrationLogo: View {
    let integration: Integration?
    var symbol = "bubble.left.and.bubble.right"
    var size: CGFloat = 34

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: size * 0.26, style: .continuous)
        Group {
            if let picture = integration.flatMap({ Self.picture($0.logo) }) {
                Image(decorative: picture, scale: 1).resizable().renderingMode(.template).interpolation(.high)
                    .scaledToFit()
                    .padding(size * 0.2)
            } else {
                Image(systemName: symbol).font(.system(size: size * 0.4, weight: .semibold))
            }
        }
        // One with no logo has no brand colour: its glyph in the text's colour on a plain tile.
        .foregroundStyle(integration == nil ? Theme.text : .white)
        .frame(width: size, height: size)
        .background(integration.map { Color(light: $0.brand, dark: $0.brand) } ?? Theme.raised, in: shape)
        // An edge, so the darkest brands (GitHub's) still read as a tile on the dark canvas.
        .overlay(shape.strokeBorder(.white.opacity(0.12)))
        .accessibilityHidden(true)
    }

    /// The logo drawn once, as its SVG says, by the name of its file.
    @MainActor static func picture(_ name: String) -> CGImage? {
        if let cached = pictures[name] { return cached }
        let picture = Bundle.module.url(forResource: name, withExtension: "svg", subdirectory: "IntegrationLogos")
            .flatMap { try? Data(contentsOf: $0) }
            .flatMap(ProjectIconImage.picture)
        pictures[name] = picture
        return picture
    }

    @MainActor private static var pictures: [String: CGImage] = [:]
}

/// Integrations: the fleet's bots, each with how it stands and opening as its page, then the
/// catalog, where Slack and Telegram install through Add Bot, web artifacts open each owned
/// hub's settings, and the rest are coming soon.
// screen: integrations
struct IntegrationsView: View {
    let fleet: Fleet
    @Binding var sheet: AppSheet?
    /// Each owned hub's web artifacts, asked for while the page shows.
    @State private var web: [HostId: HubWebArtifacts]
    @Environment(\.pages) private var pages

    /// Integrations, with `web` in place of the hubs' web artifacts for tests.
    init(fleet: Fleet, sheet: Binding<AppSheet?>, web: [HostId: HubWebArtifacts] = [:]) {
        self.fleet = fleet
        _sheet = sheet
        _web = State(initialValue: web)
    }

    var body: some View {
        let machines = fleet.botMachines
        let bots = fleet.bots.lists
        let installed = InstalledBot.all(owned: machines, machines: fleet.machines, bots: bots, groups: fleet.lists.bots)
        let asking = machines.contains { bots[$0.hostId].map { if case .asking = $0.bots { true } else { false } } ?? true }
        let notes = machines.compactMap { machine in bots[machine.hostId].flatMap { BotsNote(fleet: fleet, machine: machine, bots: $0) } }
        let available = Integration.catalog.filter { $0.installs != nil }
        let soon = Integration.catalog.filter { $0.installs == nil }
        let hubs = fleet.webArtifactHubs
        let rows = WebArtifactRows(hubs: hubs, web: web)
        let count = installed.count + rows.installed.count
        ScrollView {
            VStack(alignment: .leading, spacing: Space.p24) {
                if count > 0 || asking || !notes.isEmpty {
                    VStack(alignment: .leading, spacing: Space.p8) {
                        SectionHeader("Installed", count: count == 0 ? nil : count)
                        if count > 0 {
                            SettingsGroup {
                                ForEach(Array(installed.enumerated()), id: \.element.id) { index, bot in
                                    if index > 0 { RowDivider() }
                                    InstalledRow(bot: bot) { pages.open(.bot(hostId: bot.hostId, botId: bot.botId)) }
                                }
                                ForEach(Array(rows.installed.enumerated()), id: \.element.hostId) { index, hub in
                                    if index > 0 || !installed.isEmpty { RowDivider() }
                                    webRow(hub, named: rows.named)
                                }
                            }
                        } else if asking {
                            ProgressView().frame(maxWidth: .infinity, minHeight: 64)
                        }
                        ForEach(notes, id: \.hostId) { $0 }
                    }
                }
                VStack(alignment: .leading, spacing: Space.p8) {
                    SectionHeader("Available")
                    SettingsGroup {
                        ForEach(Array(available.enumerated()), id: \.element.id) { index, integration in
                            if index > 0 { RowDivider() }
                            CatalogRow(integration: integration, canInstall: !machines.isEmpty) { sheet = .addBot($0) }
                        }
                        ForEach(rows.available, id: \.hostId) { hub in
                            RowDivider()
                            webRow(hub, named: rows.named)
                        }
                    }
                    if !soon.isEmpty {
                        HStack(alignment: .firstTextBaseline, spacing: Space.p6) {
                            // Readable in light mode too: the label in text, the names in secondary.
                            Text("Coming soon").font(Theme.label).foregroundStyle(Theme.text)
                            Text(ListFormatter.localizedString(byJoining: soon.map(\.name)))
                                .font(Theme.body).foregroundStyle(Theme.secondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        .padding(.top, Space.p4)
                    }
                }
            }
            .padding(.top, Space.p4)
            .padding(.bottom, Space.p32)
            .pageColumn()
        }
        .background(.ground)
        .refreshable {
            await fleet.bots.reload()
            await reloadWeb()
        }
        #if os(iOS)
        .navigationTitle("Integrations")
        #endif
        .task(id: machines.map(\.hostId)) {
            fleet.bots.keep(machines.map(\.hostId)) { MachineBots(fleet: fleet, hostId: $0) }
            await fleet.bots.reload()
            // Statuses change with no event, so they are asked again while the list shows.
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(5))
                await fleet.bots.reloadStatus()
            }
        }
        .task(id: hubs.map(\.hostId)) { await reloadWeb() }
        // A bot added from here shows once Add Bot closes.
        .onChange(of: sheet) { if sheet == nil { Task { await fleet.bots.reload() } } }
        .accessibilityIdentifier("integrations")
    }

    /// `hub`'s web artifacts row, with its name when there are several hubs to tell apart.
    private func webRow(_ hub: Machine, named: Bool) -> some View {
        WebArtifactsRow(status: web[hub.hostId]?.status ?? "", hub: named ? hub.name : nil) {
            pages.open(.webArtifacts(hub.hostId))
        }
    }

    /// Asks each owned hub for its web artifacts again.
    private func reloadWeb() async {
        for hub in fleet.webArtifactHubs.map(\.hostId) {
            let model = web[hub] ?? HubWebArtifacts(fleet: fleet, hub: hub)
            web[hub] = model
            await model.reload()
        }
    }
}

/// The owned hubs' web artifacts as Integrations lists them: on, under Installed; else under
/// Available. A hub whose herder is too old to serve them gets no row: the catalog lists what
/// the fleet can use, not each machine that can't.
struct WebArtifactRows {
    let installed: [Machine]
    let available: [Machine]
    /// Whether each row names its hub: with several listed, to tell them apart.
    let named: Bool

    @MainActor init(hubs: [Machine], web: [HostId: HubWebArtifacts]) {
        let listed = hubs.filter { web[$0.hostId]?.tooOld != true }
        installed = listed.filter { web[$0.hostId]?.isOn == true }
        available = listed.filter { web[$0.hostId]?.isOn != true }
        named = listed.count > 1
    }
}

/// Web artifacts on a hub: a link glyph, whether they are on and where, opening their settings.
private struct WebArtifactsRow: View {
    let status: String
    /// The hub's name, with several hubs to tell apart.
    let hub: String?
    let open: () -> Void

    var body: some View {
        let status = status == "Off" ? "Off: public links for the files agents publish" : status
        DataRow(title: "Web artifacts", subtitle: [hub, status.isEmpty ? nil : status].compactMap(\.self).joined(separator: " · "),
                open: open) {
            IntegrationLogo(integration: nil, symbol: "link", size: 28)
        } accessories: {
            EmptyView()
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("integration-web-artifacts")
    }
}

/// An installed bot: its tile, name, kind and machine (or why it can't be managed from here),
/// and how its connection stands. One this device manages opens as its page.
private struct InstalledRow: View {
    let bot: InstalledBot
    let open: () -> Void

    var body: some View {
        DataRow(title: bot.name, subtitle: bot.detail, open: bot.reason == nil ? open : nil) {
            IntegrationLogo(integration: Integration.of(bot.kind), size: 28)
        } accessories: {
            if let state = bot.state {
                Badge(state.label, tone: state.urgency.tone, dot: true)
            }
        }
        .help(bot.reason ?? "")
        .accessibilityIdentifier("bot-\(bot.botId)")
    }
}

/// An integration herder can install: its tile and name, one line of what it does, and
/// Install.
private struct CatalogRow: View {
    let integration: Integration
    /// Whether a machine of this device's could run its bot.
    let canInstall: Bool
    let install: (BotKind) -> Void

    var body: some View {
        DataRow(title: integration.name, subtitle: integration.summary) {
            IntegrationLogo(integration: integration, size: 28)
        } accessories: {
            if let kind = integration.installs {
                Button("Install") { install(kind) }
                    .buttonStyle(.secondary).controlSize(.small)
                    .disabled(!canInstall)
                    .accessibilityIdentifier("install-\(integration.logo)")
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("integration-\(integration.logo)")
    }
}
