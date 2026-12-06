import Herder
import SwiftUI

// Integrations, for the owners of a machine: the fleet's Slack and Telegram bots as what is
// installed, then the catalog. Slack and Telegram install through Add Bot; the rest of the
// catalog is named with its logo and is coming soon (docs/integrations.md).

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
/// and dark mode; a neutral symbol for a chat herder has no logo of.
struct IntegrationLogo: View {
    let integration: Integration?
    var size: CGFloat = 34

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: size * 0.26, style: .continuous)
        Group {
            if let picture = integration.flatMap({ Self.picture($0.logo) }) {
                Image(decorative: picture, scale: 1).resizable().renderingMode(.template).interpolation(.high)
                    .scaledToFit()
                    .padding(size * 0.2)
            } else {
                Image(systemName: "bubble.left.and.bubble.right").font(.system(size: size * 0.4, weight: .semibold))
            }
        }
        .foregroundStyle(.white)
        .frame(width: size, height: size)
        .background(integration.map { Color(light: $0.brand, dark: $0.brand) } ?? Theme.avatars[5], in: shape)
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
/// catalog, where Slack and Telegram install through Add Bot and the rest are coming soon.
// screen: integrations
struct IntegrationsView: View {
    let fleet: Fleet
    @Binding var sheet: AppSheet?
    @Environment(\.pages) private var pages

    var body: some View {
        let machines = fleet.botMachines
        let bots = fleet.bots.lists
        let installed = InstalledBot.all(owned: machines, machines: fleet.machines, bots: bots, groups: fleet.lists.bots)
        let asking = machines.contains { bots[$0.hostId].map { if case .asking = $0.bots { true } else { false } } ?? true }
        let notes = machines.compactMap { machine in bots[machine.hostId].flatMap { BotsNote(fleet: fleet, machine: machine, bots: $0) } }
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                if !installed.isEmpty || asking || !notes.isEmpty {
                    VStack(alignment: .leading, spacing: 8) {
                        SectionHeading(title: "Installed", count: installed.isEmpty ? nil : installed.count)
                        if !installed.isEmpty {
                            SettingsGroup {
                                ForEach(Array(installed.enumerated()), id: \.element.id) { index, bot in
                                    if index > 0 { RowDivider() }
                                    InstalledRow(bot: bot) { pages.open(.bot(hostId: bot.hostId, botId: bot.botId)) }
                                }
                            }
                        } else if asking {
                            ProgressView().frame(maxWidth: .infinity, minHeight: 64)
                        }
                        ForEach(notes, id: \.hostId) { $0 }
                    }
                }
                VStack(alignment: .leading, spacing: 8) {
                    SectionHeading(title: "Available")
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 260), spacing: 12)], spacing: 12) {
                        ForEach(Integration.catalog) { integration in
                            CatalogCard(integration: integration, canInstall: !machines.isEmpty) { sheet = .addBot($0) }
                        }
                    }
                }
            }
            .padding(.top, 4)
            .padding(.bottom, 28)
            .pageColumn()
        }
        .background(.ground)
        .refreshable { await fleet.bots.reload() }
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
        // A bot added from here shows once Add Bot closes.
        .onChange(of: sheet) { if sheet == nil { Task { await fleet.bots.reload() } } }
        .accessibilityIdentifier("integrations")
    }
}

/// An installed bot: its tile, name, kind and machine (or why it can't be managed from here),
/// and how its connection stands. One this device manages opens as its page.
private struct InstalledRow: View {
    let bot: InstalledBot
    let open: () -> Void

    var body: some View {
        Button(action: open) {
            HStack(spacing: 12) {
                IntegrationLogo(integration: Integration.of(bot.kind))
                VStack(alignment: .leading, spacing: 2) {
                    Text(bot.name).font(.subheadline.weight(.medium)).foregroundStyle(Theme.text).lineLimit(1)
                    Text(bot.detail).font(.caption).foregroundStyle(Theme.secondary)
                        .lineLimit(bot.reason == nil ? 1 : nil)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .layoutPriority(1)
                Spacer(minLength: 8)
                if let state = bot.state {
                    StatusChip(text: state.label, urgency: state.urgency)
                }
                if bot.reason == nil {
                    Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Theme.tertiary)
                }
            }
            .padding(.horizontal, Theme.cellPadding)
            .padding(.vertical, 8)
            .frame(minHeight: Theme.tallRowHeight)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .disabled(bot.reason != nil)
        .accessibilityIdentifier("bot-\(bot.botId)")
    }
}

/// An integration of the catalog: its tile and name, one line of what it does, then Install, or
/// a quiet Coming soon.
private struct CatalogCard: View {
    let integration: Integration
    /// Whether a machine of this device's could run its bot.
    let canInstall: Bool
    let install: (BotKind) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 10) {
                IntegrationLogo(integration: integration)
                Text(integration.name).font(.subheadline.weight(.semibold)).foregroundStyle(Theme.text).lineLimit(1)
                Spacer(minLength: 0)
            }
            Text(integration.summary).font(.caption).foregroundStyle(Theme.secondary)
                .lineLimit(2, reservesSpace: true)
            HStack {
                Spacer(minLength: 0)
                if let kind = integration.installs {
                    PillButton(title: "Install", prominent: true) { install(kind) }
                        .disabled(!canInstall)
                        .accessibilityIdentifier("install-\(integration.logo)")
                } else {
                    Text("Coming soon").font(Theme.meta).foregroundStyle(Theme.tertiary)
                }
            }
            // As tall with Install as without, so a row of cards lines up.
            .frame(height: 28)
        }
        .padding(Theme.cellPadding)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.card, in: .rect(cornerRadius: Radius.lg))
        .overlay(RoundedRectangle(cornerRadius: Radius.lg).strokeBorder(Theme.stroke.opacity(0.6)))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("integration-\(integration.logo)")
    }
}
