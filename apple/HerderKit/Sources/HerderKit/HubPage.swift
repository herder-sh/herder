import Herder
import SwiftUI

/// A hub's page: how current its copy of each host is, with their sessions, and who is on it; for its owners a Secrets tab: each set with the hosts it is granted to and
/// the secrets in it, and the latest fetches. Owners create and delete sets, add, replace and
/// delete secrets, and grant a set to the hub's hosts or revoke it. A value is typed into a
/// secure field and never shown again. A Logins tab lists the provider logins in the
/// CLIProxyAPI next to the hub, and adds and removes them; a Usage tab what each of them was
/// used for on every machine.
// screen: hub-page
struct HubPage: View {
    let fleet: Fleet
    let hub: HostId
    @Environment(\.pages) private var pages
    @State private var tab = Tab.overview
    @State private var secrets: HubSecrets
    @State private var logins: HubLogins
    @State private var usage: HubUsage
    @State private var adding: LoginAdder?
    /// The removal or deletion being asked about.
    @State private var confirming: DestructiveAction?
    @State private var error: String?

    enum Tab: Hashable {
        case overview, secrets, logins, usage
    }

    init(fleet: Fleet, hub: HostId, tab: Tab = .overview) {
        self.fleet = fleet
        self.hub = hub
        _tab = State(initialValue: tab)
        _secrets = State(initialValue: HubSecrets(fleet: fleet, hub: hub))
        _logins = State(initialValue: HubLogins(fleet: fleet, hub: hub))
        _usage = State(initialValue: HubUsage(fleet: fleet, hub: hub))
    }

    /// The page with `secrets`, `logins` and `usage` in place of the hub's, for previews and
    /// tests.
    init(fleet: Fleet, hub: HostId, tab: Tab, secrets: HubSecrets, logins: HubLogins, usage: HubUsage? = nil) {
        self.fleet = fleet
        self.hub = hub
        _tab = State(initialValue: tab)
        _secrets = State(initialValue: secrets)
        _logins = State(initialValue: logins)
        _usage = State(initialValue: usage ?? HubUsage(fleet: fleet, hub: hub))
    }

    var body: some View {
        let machine = fleet.liveMachines.first { $0.hostId == hub }
        let stats = machine.flatMap { HubStats(machine: $0, sessions: fleet.sessions) }
        let owned = stats?.owned == true
        // The status sentence leads with the connection, so no chip repeats it.
        DetailPage(title: machine?.name ?? "Hub", status: stats?.status ?? "") {
            if tab == .secrets {
                IconButton(symbol: "arrow.clockwise", help: "Reload") { Task { await secrets.reload() } }
            } else if tab == .logins {
                IconButton(symbol: "arrow.clockwise", help: "Reload") { Task { await logins.reload() } }
            } else if tab == .usage {
                IconButton(symbol: "arrow.clockwise", help: "Reload") {
                    Task {
                        await logins.reload()
                        await usage.reload()
                    }
                }
            }
            IconButton(symbol: "gearshape", help: "Machine Settings") { pages.open(.machine(hub)) }
        } content: {
            if owned {
                Picker("View", selection: $tab) {
                    Text("Overview").tag(Tab.overview)
                    Text("Secrets").tag(Tab.secrets)
                    Text("Logins").tag(Tab.logins)
                    Text("Usage").tag(Tab.usage)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .fixedSize()
                .accessibilityIdentifier("hub-tabs")
            }
            if owned && tab == .logins {
                ProviderLoginsSection(logins: logins, owner: owned, add: { adding = LoginAdder(logins: logins) },
                                      signInAgain: { adding = LoginAdder(logins: logins, again: $0) },
                                      remove: { confirming = removal(of: $0, hub: machine?.name ?? "") })
                if let error {
                    Text(error).font(.footnote).foregroundStyle(Theme.failure)
                        .accessibilityIdentifier("provider-logins-change-error")
                }
            } else if owned && tab == .usage {
                HubUsageSection(usage: usage, logins: logins,
                                hostNames: Dictionary((machine?.hosts ?? []).map { ($0.hostId, $0.hostName) }) { a, _ in a })
            } else if owned && tab == .secrets {
                HubSecretsTab(secrets: secrets, hub: machine)
            } else if let stats {
                HubOverview(fleet: fleet, hub: stats)
                // This hub's own remote access: each hub of a fleet has its own.
                if owned {
                    RemoteAccessReader(fleet: fleet, hub: hub) { access, _ in
                        RemoteAccessSection(access: access) { pages.open(.remoteAccess(hub)) }
                    }
                }
                if let machine, machine.connection == .connected {
                    PeopleLink(hostId: machine.hostId)
                }
            }
        }
        .task(id: tab) {
            switch tab {
            case .secrets: await secrets.reload()
            case .logins, .usage: await logins.reload()
            case .overview: break
            }
        }
        .sheet(item: Binding(get: { adding.map(AdderItem.init) }, set: { if $0 == nil { adding = nil } })) { item in
            AddProviderLoginSheet(adder: item.adder)
        }
        .destructiveConfirmation($confirming)
    }

    /// What deleting one of the hub's logins asks first, the same as from the Providers list.
    static func removal(of login: ProviderLogin, hub: String,
                        perform: @escaping @MainActor () async -> String?) -> DestructiveAction {
        .hubLogin(login.email ?? login.label ?? login.name, label: login.label ?? "",
                  provider: ModelCatalog.providerName(login.provider), hub: hub, perform: perform)
    }

    private func run(_ action: () async throws -> Void) async {
        error = nil
        do { try await action() } catch { self.error = describe(error) }
    }

    /// Runs `action` for a confirmation: nil once done, else why it was refused.
    private func attempt(_ action: () async throws -> Void) async -> String? {
        do {
            try await action()
            return nil
        } catch {
            return describe(error)
        }
    }

    /// What deleting `login` from the hub named `hub` asks first.
    private func removal(of login: ProviderLogin, hub: String) -> DestructiveAction {
        Self.removal(of: login, hub: hub) { await attempt { try await logins.remove(login) } }
    }
}

/// The login being added, as a sheet item.
private struct AdderItem: Identifiable {
    let adder: LoginAdder
    var id: ObjectIdentifier { ObjectIdentifier(adder) }
}

/// A hub's overview: its sessions and size as quiet chips, then a row per host with how
/// current the hub's copy of it is.
struct HubOverview: View {
    let fleet: Fleet
    let hub: HubStats
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    #endif

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            FlowLayout(spacing: 6) {
                Chip(text: hub.sessions == 1 ? "1 session" : "\(hub.sessions) sessions")
                    .help(Self.breakdown(hub.byState))
                if hub.count(.idle) > 0 { Chip(text: "\(hub.count(.idle)) idle") }
                if hub.count(.archived) > 0 { Chip(text: "\(hub.count(.archived)) archived") }
                if let size = hub.size { Chip(text: size) }
            }
            VStack(alignment: .leading, spacing: 8) {
                SectionHeading(title: "Hosts", count: hub.hosts.count)
                if hub.hosts.isEmpty {
                    Text("No host backs up to this hub yet. Link one from its machine's Backup settings.")
                        .font(.subheadline).foregroundStyle(Theme.tertiary)
                } else {
                    SortableTable("hub.hosts", rows: hub.hosts, sortedBy: TableSort(column: "Host"), columns: columns)
                }
            }
        }
    }

    private var compact: Bool {
        #if os(iOS)
        sizeClass == .compact
        #else
        false
        #endif
    }

    private var columns: [SortableColumn<HubStats.Host>] {
        let now = hub.now
        var columns: [SortableColumn<HubStats.Host>] = [
            SortableColumn("Host", value: \.name) { host in
                HStack(spacing: 6) {
                    Circle().fill(host.online ? Theme.success : Theme.failure).frame(width: 6, height: 6)
                    Text(host.name).fontWeight(.semibold).lineLimit(1)
                }
            },
            SortableColumn("Freshness", width: compact ? nil : 220, value: { $0.freshness.behind(now: now) }) { host in
                FreshnessCell(host: host, now: now)
            },
        ]
        if !compact {
            columns += [
                SortableColumn("Sessions", width: 70, alignment: .trailing, value: \.sessions) { host in
                    Text("\(host.sessions)").monospacedDigit()
                },
                SortableColumn("Top projects") { host in
                    Text(host.topProjects.map { "\($0.name) \($0.sessions)" }.joined(separator: " · "))
                        .font(Theme.meta).foregroundStyle(Theme.secondary).lineLimit(1)
                },
            ]
        }
        return columns
    }

    /// "3 running · 1 needs you · 49 idle": the sessions' states, on hover over their chip.
    nonisolated static func breakdown(_ byState: [SessionState: Int]) -> String {
        let order: [SessionState] = [.running, .needsYou, .waiting, .idle, .done, .error, .moved, .archived]
        return order.compactMap { state in byState[state].map { "\($0) \(state.label.lowercased())" } }
            .joined(separator: " · ")
    }
}

/// How current the hub's copy of a host is: "✓ caught up" with its last batch, or "6 h
/// behind" with a "Why?" that explains it.
private struct FreshnessCell: View {
    let host: HubStats.Host
    let now: Date
    @State private var explaining = false

    var body: some View {
        HStack(spacing: 6) {
            if let why = host.freshness.why(host: host.name, now: now) {
                Chip(text: host.freshness.label(now: now), tint: Theme.attention)
                Button("Why?") { explaining.toggle() }
                    .buttonStyle(.plain)
                    .font(Theme.meta)
                    .foregroundStyle(Theme.link)
                    .accessibilityIdentifier("freshness-why-\(host.id)")
                    .popover(isPresented: $explaining) {
                        Text(why)
                            .font(Theme.body)
                            .foregroundStyle(Theme.text)
                            .fixedSize(horizontal: false, vertical: true)
                            .frame(width: 300, alignment: .leading)
                            .padding(14)
                            .presentationCompactAdaptation(.popover)
                    }
            } else {
                Chip(text: host.freshness.label(now: now), tint: Theme.success)
                if let last = host.lastBatch ?? { if case .caughtUp(let last) = host.freshness { last } else { nil } }() {
                    RelativeTime(date: last).font(Theme.meta).foregroundStyle(Theme.tertiary).lineLimit(1)
                }
            }
        }
    }
}
