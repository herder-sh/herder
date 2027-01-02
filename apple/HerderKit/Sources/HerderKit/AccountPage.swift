import Herder
import SwiftUI

/// One row of an account page's Machines table: an account of the login on a machine, or a
/// machine that lacks the login; how the login stands there, and how many sessions use it.
struct AccountMachine: Equatable, Identifiable {
    enum LoginState: Equatable {
        case signedIn
        /// The provider reported the account logged out, at `since` when known.
        case signedOut(since: Date?)
        case notSetUp
    }

    let place: ProviderAccounts.Place
    /// The login's account there; none where it is not set up.
    let account: Account?
    let state: LoginState
    let sessions: Int

    var id: String { "\(place.hostId)/\(account?.accountId ?? "")" }

    /// Runs the provider's own login again in the account's config directory, on its machine,
    /// as a job in Activity; nothing where the login is not set up.
    @MainActor @discardableResult
    func signIn(in fleet: Fleet) -> JobKey? {
        account.map { fleet.relogin($0.accountId, on: place.hostId) }
    }

    /// Whether the user may remove the row's account from its machine: they own the machine,
    /// and it is not one of a hub's logins, which leave on the hub's Logins page.
    var removable: Bool {
        guard let account else { return false }
        return account.hubLogin == nil && place.owner
    }

    /// What removing the row's account, the `provider` login `identity`, asks first: it goes
    /// from this machine alone, and what stays behind.
    @MainActor func removal(_ identity: String, label: String, provider: String,
                 perform: @escaping @MainActor () async -> String?) -> DestructiveAction {
        let machine = place.name
        let recovery = if account?.endpoint == nil {
            "The sign-in stays on \(machine)’s disk, so adding it again is instant."
        } else if account?.keySecret != nil {
            "Its key stays on the hub, so adding it again is instant."
        } else {
            "Add it again with its endpoint and key."
        }
        var consequences = ["Other machines and the hub are not changed."]
        if account?.endpoint != nil { consequences.insert("\(machine) forgets the endpoint and its key.", at: 0) }
        return DestructiveAction(
            verb: "Remove", object: account?.endpoint == nil ? "\(provider) login" : "\(provider) endpoint",
            identity: identity, detail: label.caseInsensitiveCompare(identity) == .orderedSame ? "" : label,
            scope: .machine(machine), consequences: consequences, recovery: recovery, perform: perform)
    }

    /// Removes the row's account from its machine. Nil once removed; else the daemon's refusal,
    /// which names the sessions or settings that still use the account.
    @MainActor
    func remove(through send: @MainActor (HostId, CommandBody) async throws -> CommandResult) async -> String? {
        guard let account else { return nil }
        do {
            _ = try await send(place.hostId, .removeAccount(accountId: account.accountId))
            return nil
        } catch {
            return "\(place.name): \(describe(error))"
        }
    }

    /// The machines that have the login, an account a row, then those that lack it.
    static func rows(_ login: ProviderAccounts.Login, machines: [Machine],
                     summaries: [MachineSummary]) -> [AccountMachine] {
        let on = login.on.flatMap { place in
            let accounts = machines.first { $0.hostId == place.hostId }?.accounts
                .filter { place.accounts.contains($0.accountId) } ?? []
            let counts = summaries.first { $0.hostId == place.hostId }?.accounts ?? []
            return accounts.map { account in
                AccountMachine(place: place, account: account,
                               state: account.needsLogin.map { .signedOut(since: Timestamp.date($0)) } ?? .signedIn,
                               sessions: counts.first { $0.accountId == account.accountId }?.sessions ?? 0)
            }
        }
        return on + login.missing.map { AccountMachine(place: $0, account: nil, state: .notSetUp, sessions: 0) }
    }
}

extension Account {
    /// The command that sets this account's `label` and `fallback` (nil keeps it). A login
    /// account takes `configDir`, nil for the provider's default; an endpoint account never
    /// takes one, as the daemon refuses it there, and takes `endpoint` and `key` or `keySecret`
    /// instead, each nil to keep it. The key is sent only when replaced, and never read back.
    func settings(label: String, configDir: String?, fallback: Bool?, endpoint: String? = nil,
                  key: String? = nil, keySecret: SecretRef? = nil) -> CommandBody {
        let isEndpoint = self.endpoint != nil
        return .setAccountSettings(accountId: accountId, label: label, configDir: isEndpoint ? nil : configDir,
                                   fallback: fallback, endpoint: isEndpoint ? endpoint : nil,
                                   key: isEndpoint ? key : nil, keySecret: isEndpoint ? keySecret : nil)
    }
}

extension WindowLeft {
    /// When the window resets, by the clock and from now: "resets 23:20 · in 2 h 10 min", with
    /// the day when it is not today: "resets Thu 09:00 · in 2 d 14 h".
    static func resetLine(_ at: Date?, now: Date, calendar: Calendar = .current) -> String {
        guard let at else { return "" }
        let time = Date.FormatStyle(date: .omitted, time: .shortened, locale: calendar.locale ?? .current,
                                    calendar: calendar, timeZone: calendar.timeZone)
        let clock = calendar.isDate(at, inSameDayAs: now)
            ? at.formatted(time)
            : "\(at.formatted(Date.FormatStyle(locale: calendar.locale ?? .current, calendar: calendar, timeZone: calendar.timeZone).weekday(.abbreviated))) \(at.formatted(time))"
        let minutes = max(0, Int(at.timeIntervalSince(now)) / 60)
        let (days, hours) = (minutes / 1440, minutes % 1440 / 60)
        let left = if days > 0 { "\(days) d \(hours) h" }
            else if hours > 0 { "\(hours) h \(minutes % 60) min" }
            else if minutes > 0 { "\(minutes) min" }
            else { "under a minute" }
        return "resets \(clock) · in \(left)"
    }
}

/// One login's page: what is left of its plan's limits, in large type, as that is why it is
/// opened; what it cost over the last week; each machine with how the login stands there and
/// its fix, Sign in again or Set up; then its display label and its role in rotation, which
/// apply on every machine the user owns. An endpoint account shows its endpoint in place of
/// limits and config directories, has no login to sign in to again, and lets an owner change
/// the endpoint and replace the key, which is never shown.
// screen: account-page
struct AccountPage: View {
    let fleet: Fleet
    let loginId: String
    @Environment(\.pages) private var pages
    /// The id the login has since its endpoint changed here, as accounts on one endpoint are
    /// one login.
    @State private var movedTo: String?
    @State private var endpoint = ""
    @State private var key = ""
    /// Whether the owner chose to type a key in place of the hub's.
    @State private var typingKey = false
    @FocusState private var editingEndpoint: Bool
    @State private var setup: ProvidersView.Setup?
    @State private var label = ""
    @State private var fallback = false
    @State private var editingDirectory: AccountMachine?
    @State private var directory = ""
    @State private var error: String?
    @State private var removing: DestructiveAction?
    /// The hub login being signed in again.
    @State private var signingIn: LoginAdder?
    @State private var saves = Autosave()
    @FocusState private var editingLabel: Bool
    private let period = UsagePeriod.week

    private var login: ProviderAccounts.Login? {
        ProviderAccounts(machines: fleet.machines, hubLogins: fleet.providerLogins).groups.flatMap(\.logins)
            .first { $0.id == (movedTo ?? loginId) }
    }

    var body: some View {
        let login = login
        let rows = login.map { AccountMachine.rows($0, machines: fleet.machines, summaries: fleet.lists.machines) } ?? []
        DetailPage(title: login?.title ?? "Account",
                   chip: login.flatMap { Self.chip($0, rows: rows) },
                   status: login.map(status) ?? "") {
            if let login { ProviderMark(provider: login.provider, size: 28) }
        } actions: {
            // A machine it's missing on sets it up from its own row: one control per action.
        } content: {
            if let login, let url = login.endpoint {
                // The owner reads and changes the endpoint in Settings; a member only reads it.
                if !rows.contains(where: { $0.place.owner }) {
                    endpointSection(url, fromHub: login.keyFromHub).detailSection("Endpoint")
                }
                usage(login).detailSection(period.title)
                machines(login, rows: rows).detailSection("Machines")
                settings(login, rows: rows).detailSection("Settings")
                AboutSection {
                    DetailRow(label: "Provider", value: ModelCatalog.providerName(login.provider))
                    ForEach(rows.filter { $0.account != nil }) { row in
                        DetailRow(label: row.place.name, value: row.account?.accountId ?? "", mono: true)
                    }
                }
                dangerZone(login, rows: rows)
            } else if let login, let name = login.hubLogin {
                // Where it lives comes first: one email can be a hub login and a machine login.
                fromHub(login).detailSection("Hub")
                limits(login).detailSection("Limits")
                usage(login).detailSection(period.title)
                machines(login, rows: rows).detailSection("Machines")
                AboutSection {
                    DetailRow(label: "Provider", value: ModelCatalog.providerName(login.provider))
                    if let email = login.email { DetailRow(label: "Email", value: email) }
                    DetailRow(label: "Hub login", value: name, mono: true)
                    ForEach(rows.filter { $0.account != nil }) { row in
                        DetailRow(label: row.place.name, value: row.account?.accountId ?? "", mono: true)
                    }
                }
            } else if let login {
                limits(login).detailSection("Limits")
                usage(login).detailSection(period.title)
                machines(login, rows: rows).detailSection("Machines")
                settings(login, rows: rows).detailSection("Settings")
                AboutSection {
                    DetailRow(label: "Provider", value: ModelCatalog.providerName(login.provider))
                    if let email = login.email { DetailRow(label: "Email", value: email) }
                    ForEach(rows.filter { $0.account != nil }) { row in
                        DetailRow(label: row.place.name, value: row.account?.accountId ?? "", mono: true)
                    }
                }
                dangerZone(login, rows: rows)
            } else {
                EmptyState(symbol: "person.crop.circle.badge.questionmark", title: "Account not found",
                           message: "It is no longer on any of your machines.")
            }
        }
        .task { await fleet.refreshUsage(over: period) }
        .task(id: login?.hubLogin == nil ? [] : fleet.loginHubs) {
            if login?.hubLogin != nil { await fleet.pollProviderLogins() }
        }
        .task(id: login?.endpoint) {
            // Whether each machine reaches the hub's logins at this endpoint, to offer its key.
            if login?.endpoint != nil { await fleet.refreshHubLogins(on: editable(rows).map(\.0)) }
        }
        .onAppear { reset() }
        .onChange(of: loginId) { movedTo = nil; reset() }
        .onChange(of: editingEndpoint) { if !editingEndpoint { saveEndpoint(rows) } }
        .onChange(of: editingLabel) { if !editingLabel { saveLabel(rows) } }
        .sheet(item: $setup) { setup in
            AddAccountSheet(fleet: fleet, hostId: setup.hostId, initialProvider: setup.draft.provider,
                            initialDraft: setup.draft)
        }
        .alert("Config directory on \(editingDirectory?.place.name ?? "")", isPresented: Binding(
            get: { editingDirectory != nil }, set: { if !$0 { editingDirectory = nil } })) {
            TextField("Provider default", text: $directory)
                .autocorrectionDisabled()
            Button("Save") { if let editingDirectory { saveDirectory(editingDirectory) } }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Leave it empty for the provider’s default login. Archive every session on the machine first.")
        }
        .destructiveConfirmation($removing)
        .sheet(item: Binding(get: { signingIn.map(AdderItem.init) }, set: { if $0 == nil { signingIn = nil } })) { item in
            AddProviderLoginSheet(adder: item.adder, hub: login?.hub?.name ?? "")
        }
    }

    /// Beside the title: what stops the login, signed out on a machine or as its hub reports it;
    /// else a hub login's scope.
    static func chip(_ login: ProviderAccounts.Login, rows: [AccountMachine], now: Date = .now) -> StatusChip? {
        if let state = login.stateOnHub, state != .active, let text = login.hubState(now: now)?.text {
            let urgency: Urgency = switch state {
            case .needsSignIn: .needsYou
            case .error: .failing
            case .active, .coolingDown, .disabled: .quiet
            }
            return StatusChip(text: text, urgency: urgency)
        }
        if rows.contains(where: { if case .signedOut = $0.state { true } else { false } }) {
            return StatusChip(text: "Signed out", urgency: .needsYou)
        }
        return scope(login).map { StatusChip(text: $0) }
    }

    /// The fields as the login has them.
    private func reset() {
        guard let login else { return }
        label = login.account.label
        fallback = !login.fallbackOn.isEmpty && login.fallbackOn.count == login.on.count
        endpoint = login.endpoint ?? ""
        key = ""
        typingKey = false
    }

    /// "Claude · work · on 2 machines · primary": accounts with the same provider and email
    /// share one login, and its limits.
    private func status(_ login: ProviderAccounts.Login) -> String {
        let on = login.on.count == 1 ? "on 1 machine" : "on \(login.on.count) machines"
        let rotation = login.fallbackOn.isEmpty ? "primary"
            : login.fallbackOn.count == login.on.count ? "fallback"
            : "fallback on \(login.fallbackOn.map(\.name).joined(separator: ", "))"
        // The hub's proxy says what it is in its title.
        let kind = login.hubLogin != nil ? "hub login" : login.endpoint == nil || login.isHubProxy ? nil : "endpoint"
        let parts: [String?] = [ModelCatalog.providerName(login.provider), login.subtitle, kind, on, rotation]
        return parts.compactMap(\.self).joined(separator: " · ")
    }

    /// Where a hub login lives, beside its title, in the words of its scope everywhere:
    /// "Hub · all machines". A machine's own login has none, as its Machines table says where
    /// it is.
    nonisolated static func scope(_ login: ProviderAccounts.Login) -> String? {
        login.hubLogin == nil ? nil : "Hub · all machines"
    }

    // MARK: Hub login

    /// Where a hub login's name and fallback mark are set: on the hub, once for every host.
    /// Its owners get a link to the hub's Logins tab; a member only reads where they are.
    @ViewBuilder private func fromHub(_ login: ProviderAccounts.Login) -> some View {
        let hub = fleet.machines.first { $0.hostId == login.hub?.hostId }
        VStack(alignment: .leading, spacing: Space.p8) {
            SectionHeader("Hub").frame(minHeight: Theme.sectionHeight)
            if login.signedOutOnHub {
                HubSignedOutCallout(login: login) { signingIn = LoginAdder(fleet: fleet, again: login) }
            }
            Callout(tone: .info, title: hub.map { "Shared by \($0.name) with every machine connected to it" }
                        ?? "Shared by the hub with every machine connected to it",
                    message: Self.hubNote(owner: hub?.role == .owner)) {
                if let hub, hub.role == .owner {
                    Button("Open hub logins", systemImage: "arrow.up.right") { pages.open(.hub(hub.hostId, tab: .logins)) }
                        .buttonStyle(.ghost)
                        .accessibilityIdentifier("account-hub-logins")
                }
            }
        }
    }

    /// What a hub login's page says about where it is changed.
    nonisolated static func hubNote(owner: Bool) -> String {
        owner
            ? "Its name and fallback setting are the hub’s. Change or remove it in the hub’s Logins tab."
            : "Its name and fallback setting are the hub’s. Only the hub’s owners see its state, sign it in again, change or remove it."
    }

    /// The hub that serves `hosts`: of those that list one of them, the one that heard from it
    /// last, as a hub keeps listing a machine that moved to another. Of a hub saved twice, as
    /// under an old host id, the connected one.
    nonisolated static func hub(of hosts: [HostId], in machines: [Machine]) -> Machine? {
        let listing = machines.filter { hub in hub.hosts.contains { hosts.contains($0.hostId) } }
        guard listing.count > 1 else { return listing.first }
        let heard = listing.map { hub in
            hub.hosts.filter { hosts.contains($0.hostId) }.compactMap { Timestamp.date($0.lastSeen) }.max() ?? .distantPast
        }
        guard let latest = heard.max(), let at = heard.firstIndex(of: latest) else { return nil }
        let hub = listing[at]
        guard hub.connection != .connected, !hub.fingerprint.isEmpty else { return hub }
        return listing.first {
            $0.connection == .connected && $0.fingerprint.caseInsensitiveCompare(hub.fingerprint) == .orderedSame
        } ?? hub
    }

    // MARK: Endpoint

    /// Where an endpoint account runs, in place of limits: the server behind it holds them.
    private func endpointSection(_ url: String, fromHub: Bool) -> some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            SectionHeader("Endpoint").frame(minHeight: Theme.sectionHeight)
            VStack(alignment: .leading, spacing: Space.p4) {
                Text(url).font(Theme.mono).foregroundStyle(Theme.text).lineLimit(1).truncationMode(.middle)
                    .textSelection(.enabled)
                Text(ProviderAccounts.Login.endpointNote(fromHub: fromHub))
                    .font(Theme.meta).foregroundStyle(Theme.tertiary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(Theme.cellPadding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .surface()
            .accessibilityElement(children: .combine)
        }
    }

    // MARK: Limits

    private func limits(_ login: ProviderAccounts.Login) -> some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            SectionHeader("Limits").frame(minHeight: Theme.sectionHeight)
            if login.session == nil && login.weekly == nil {
                Text("No limits reported yet").font(Theme.body).foregroundStyle(Theme.tertiary)
            } else {
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .top, spacing: Space.p12) { windows(login) }
                    VStack(spacing: Space.p12) { windows(login) }
                }
            }
        }
    }

    @ViewBuilder private func windows(_ login: ProviderAccounts.Login) -> some View {
        if let session = login.session { window("Session (5 hours)", session) }
        if let weekly = login.weekly { window("Week", weekly) }
    }

    private func window(_ label: String, _ window: WindowLeft) -> some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            Text(label).font(Theme.label).foregroundStyle(Theme.secondary)
            Text("\(Int(window.percentLeft.rounded()))% left")
                .font(Theme.page.monospacedDigit())
                .foregroundStyle(window.headroom == .plenty ? Theme.text : window.headroom.color)
            HeadroomMeter(window: window)
            Text(WindowLeft.resetLine(window.resetsAt, now: .now)).font(Theme.meta).foregroundStyle(Theme.tertiary)
        }
        .lineLimit(1)
        .padding(Theme.cellPadding)
        .frame(minWidth: 240, maxWidth: .infinity, alignment: .leading)
        .surface()
        .accessibilityElement(children: .combine)
    }

    // MARK: Usage

    /// The week's cost and tokens on every machine, and how often the login ran out.
    private func usage(_ login: ProviderAccounts.Login) -> some View {
        let report = fleet.usageCache[period].map { UsageReport($0.machines, in: fleet.machines) }
        let usage = report?.logins[login.id] ?? UsageReport.Login()
        return VStack(alignment: .leading, spacing: Space.p8) {
            SectionHeader(period.title).frame(minHeight: Theme.sectionHeight)
            SettingsGroup {
                if report == nil {
                    ProgressView().controlSize(.small)
                        .frame(maxWidth: .infinity, minHeight: Theme.rowHeight)
                } else {
                    ForEach(Array(Self.usageRows(usage).enumerated()), id: \.offset) { index, row in
                        if index > 0 { RowDivider() }
                        SettingRow(label: row.label, hint: row.hint) {
                            Text(row.value).font(Theme.body.monospacedDigit()).foregroundStyle(Theme.secondary)
                        }
                    }
                }
            }
        }
    }

    /// The period's cost, and how often the login ran out and herder moved sessions off or
    /// onto it, one fact a row.
    nonisolated static func usageRows(_ usage: UsageReport.Login) -> [(label: String, hint: String, value: String)] {
        [
            (label: "Cost", hint: "\(UsageReport.tokens(usage.amount.tokens)) tokens, at API prices",
             value: UsageReport.dollars(usage.amount)),
            (label: "Limit hits", hint: "Times it ran out", value: "\(usage.limitHits)"),
            (label: "Moved off it", hint: "Sessions herder moved to another account", value: "\(usage.failoversOut)"),
            (label: "Moved onto it", hint: "Sessions herder moved here from another account",
             value: "\(usage.failoversIn)"),
        ]
    }

    // MARK: Machines

    private func machines(_ login: ProviderAccounts.Login, rows: [AccountMachine]) -> some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            SectionHeader("Machines", count: rows.count).frame(minHeight: Theme.sectionHeight)
            ViewThatFits(in: .horizontal) {
                table(login, rows: rows).frame(minWidth: 660, maxWidth: .infinity, alignment: .leading)
                list(login, rows: rows)
            }
            .surface()
            if let error { Callout(.danger, title: "The config directory didn’t change", message: error) }
        }
    }

    private func table(_ login: ProviderAccounts.Login, rows: [AccountMachine]) -> some View {
        // Fixed columns after the name's, which takes the room left: the table spans its card,
        // and each value sits under its header.
        let local = login.endpoint == nil && login.hubLogin == nil
        return VStack(spacing: 0) {
            HStack(spacing: Space.p12) {
                Text("Machine").frame(maxWidth: .infinity, alignment: .leading)
                Text(local ? "Login" : "State").frame(width: Self.stateWidth, alignment: .leading)
                Text(local ? "Config directory" : "Account").frame(width: Self.directoryWidth, alignment: .leading)
                Text("Sessions").frame(width: Self.sessionsWidth, alignment: .trailing)
                Color.clear.frame(width: Self.fixWidth, height: 1)
            }
            .font(Theme.caption)
            .foregroundStyle(Theme.tertiary)
            .padding(.vertical, Space.p8)
            ForEach(rows) { row in
                RowDivider()
                HStack(spacing: Space.p12) {
                    Text(row.place.name).font(Theme.body).foregroundStyle(Theme.text)
                        .truncationMode(.middle)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    state(login, row).frame(width: Self.stateWidth, alignment: .leading)
                    Text(directory(row)).font(Theme.monoSmall).foregroundStyle(Theme.secondary)
                        .truncationMode(.middle)
                        .frame(width: Self.directoryWidth, alignment: .leading)
                    Text(row.account == nil ? "" : "\(row.sessions)").font(Theme.body.monospacedDigit())
                        .foregroundStyle(Theme.text)
                        .frame(width: Self.sessionsWidth, alignment: .trailing)
                    fix(login, row: row).frame(width: Self.fixWidth, alignment: .trailing)
                }
                .lineLimit(1)
                .frame(minHeight: Theme.rowHeight)
            }
        }
        .padding(.horizontal, Theme.cellPadding)
    }

    private static let stateWidth: CGFloat = 140
    private static let directoryWidth: CGFloat = 140
    private static let sessionsWidth: CGFloat = 56
    private static let fixWidth: CGFloat = 136

    private func list(_ login: ProviderAccounts.Login, rows: [AccountMachine]) -> some View {
        VStack(spacing: 0) {
            ForEach(Array(rows.enumerated()), id: \.element.id) { index, row in
                if index > 0 { RowDivider() }
                HStack(spacing: Space.p12) {
                    VStack(alignment: .leading, spacing: Space.p4) {
                        HStack(spacing: Space.p8) {
                            Text(row.place.name).font(Theme.body).foregroundStyle(Theme.text)
                            state(login, row)
                        }
                        if row.account != nil {
                            Text("\(directory(row)) · \(row.sessions == 1 ? "1 session" : "\(row.sessions) sessions")")
                                .font(Theme.monoSmall).foregroundStyle(Theme.tertiary).truncationMode(.middle)
                        }
                    }
                    .lineLimit(1)
                    Spacer(minLength: Space.p8)
                    fix(login, row: row)
                }
                .padding(.horizontal, Theme.cellPadding)
                .padding(.vertical, Space.p8)
                .frame(minHeight: Theme.tallRowHeight)
            }
        }
    }

    @ViewBuilder private func state(_ login: ProviderAccounts.Login, _ row: AccountMachine) -> some View {
        if let onHub = login.hubState(short: true) {
            // A hub login stands the same on every machine: as its hub reports it.
            Badge(row.place.connected ? onHub.text : "Not connected", tone: row.place.connected ? onHub.tone : .neutral,
                  dot: true)
        } else {
            ownState(row)
        }
    }

    @ViewBuilder private func ownState(_ row: AccountMachine) -> some View {
        switch row.state {
        case .signedIn:
            let ready = row.account?.endpoint == nil ? "Signed in" : "Ready"
            Badge(row.place.connected ? ready : "Not connected", tone: row.place.connected ? .success : .neutral,
                  dot: true)
        case .signedOut(let since):
            let age = Timestamp.age(since, now: .now)
            Badge(age.isEmpty ? "Signed out" : "Signed out · \(age == "now" ? "just now" : "\(age) ago")",
                  tone: .warning, dot: true)
        case .notSetUp:
            Text("Not set up").font(Theme.meta).foregroundStyle(Theme.tertiary)
        }
    }

    /// The account's config directory there; an endpoint account's id, as herder picks its
    /// directory and it needs no login.
    private func directory(_ row: AccountMachine) -> String {
        guard let account = row.account else { return "" }
        if account.endpoint != nil || account.hubLogin != nil { return account.accountId }
        return account.configDir ?? "default"
    }

    /// The row's fix, Sign In Again or Set Up, then ⋯ for the rest: every row ends the same way,
    /// its ⋯ on one edge, held empty where a row has nothing behind it.
    private func fix(_ login: ProviderAccounts.Login, row: AccountMachine) -> some View {
        let canManage = row.place.owner && row.place.connected
        // An endpoint account, or a hub login, has no login here to sign in to, nor a directory
        // to choose.
        let hasMore = row.account != nil && row.account?.endpoint == nil && row.account?.hubLogin == nil
        return HStack(spacing: Space.p6) {
            switch row.state {
            case .notSetUp:
                Button(row.place.needsInstall ? "Install & set up" : "Set up") { setUp(login, on: row.place) }
                    .buttonStyle(.secondary)
                    .controlSize(.small)
                    .disabled(!canManage)
            case .signedOut where login.hubLogin == nil:
                Button("Sign in again") { row.signIn(in: fleet) }
                    .buttonStyle(.secondary)
                    .controlSize(.small)
                    .disabled(!canManage)
            case .signedIn, .signedOut:
                EmptyView()
            }
            if hasMore { more(row) } else { Color.clear.frame(width: ControlHeight.sm, height: 1) }
        }
    }

    private func more(_ row: AccountMachine) -> some View {
        MoreMenu(help: "More for \(row.place.name)") {
            Button("Sign in again", systemImage: "person.crop.circle.badge.checkmark") {
                row.signIn(in: fleet)
            }
            Button("Change config directory…", systemImage: "folder") {
                directory = row.account?.configDir ?? ""
                editingDirectory = row
            }
        }
        .controlSize(.small)
        .disabled(!(row.place.owner && row.place.connected))
    }

    // MARK: Settings

    private func settings(_ login: ProviderAccounts.Login, rows: [AccountMachine]) -> some View {
        let canManage = rows.contains { $0.account != nil && $0.place.owner && $0.place.connected }
        return SettingsList(title: "Settings",
                            caption: login.endpoint == nil ? "" : ProviderAccounts.Login.endpointNote(fromHub: login.keyFromHub)) {
            SettingRow(label: "Display label", hint: "On every machine you own", saved: saves["Display label"]) {
                TextField(login.account.accountId, text: $label)
                    .textFieldStyle(.plain)
                    .foregroundStyle(Theme.text)
                    .multilineTextAlignment(.trailing)
                    .autocorrectionDisabled()
                    .focused($editingLabel)
                    .onSubmit { saveLabel(rows) }
                    .padding(.horizontal, Space.p8)
                    .frame(maxWidth: 240, minHeight: ControlHeight.md)
                    .surface(radius: Radius.md, border: Theme.strokeStrong)
                    .accessibilityIdentifier("account-label")
            }
            // The endpoint and its key are the owner's: a member never sees the key's field.
            if login.endpoint != nil && rows.contains(where: { $0.place.owner }) {
                RowDivider()
                SettingRow(label: "Endpoint", hint: "On every machine you own", saved: saves["Endpoint"]) {
                    TextField("http://127.0.0.1:8317", text: $endpoint)
                        .textFieldStyle(.plain)
                        .font(Theme.mono)
                        .foregroundStyle(Theme.text)
                        .multilineTextAlignment(.trailing)
                        .autocorrectionDisabled()
                        .focused($editingEndpoint)
                        .onSubmit { saveEndpoint(rows) }
                        .padding(.horizontal, Space.p8)
                        .frame(maxWidth: 240, minHeight: ControlHeight.md)
                        .surface(radius: Radius.md, border: Theme.strokeStrong)
                        .accessibilityIdentifier("account-endpoint")
                }
                RowDivider()
                SettingRow(label: "Key", hint: Self.keyHint(fromHub: login.keyFromHub, typing: typingKey),
                           saved: saves["Key"]) {
                    HStack(spacing: Space.p8) {
                        if login.keyFromHub && !typingKey {
                            Button("Use own key") { typingKey = true }
                                .buttonStyle(.secondary).controlSize(.small)
                                .accessibilityIdentifier("account-key-hub")
                        } else {
                            SecureField(login.keyFromHub ? "Type a key" : "Unchanged", text: $key)
                                .textFieldStyle(.plain)
                                .foregroundStyle(Theme.text)
                                .multilineTextAlignment(.trailing)
                                .onSubmit { saveKey(rows) }
                                .padding(.horizontal, Space.p8)
                                .frame(maxWidth: 240, minHeight: ControlHeight.md)
                                .surface(radius: Radius.md, border: Theme.strokeStrong)
                                .accessibilityIdentifier("account-key")
                            if login.keyFromHub {
                                Button("Cancel") { typingKey = false; key = "" }
                                    .buttonStyle(.ghost).controlSize(.small)
                            } else if canUseHubKey(login, rows: rows) {
                                Button("Use the hub’s key") { useHubKey(rows) }
                                    .buttonStyle(.secondary).controlSize(.small)
                            }
                        }
                    }
                }
            }
            RowDivider()
            SettingRow(label: "Rotation", hint: rotationHint(login),
                       help: "A fallback login is picked for new sessions and failover only once every other \(ModelCatalog.providerName(login.provider)) account is at its limit or signed out. Choosing it by name still uses it.",
                       saved: saves["Rotation"]) {
                Picker("Rotation", selection: $fallback) {
                    Text("Primary").tag(false)
                    Text("Fallback").tag(true)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .frame(width: 180)
                .onChange(of: fallback) { saveRotation(rows) }
            }
        }
        .font(Theme.body)
        .disabled(!canManage)
    }

    static func keyHint(fromHub: Bool, typing: Bool) -> String {
        if fromHub && !typing { return "Key from the hub, each machine’s own" }
        return fromHub ? "Kept on each machine in place of the hub’s" : "Never shown; type a new one to replace it"
    }

    /// Whether every machine the owner can change reaches its hub's logins at the login's
    /// endpoint, so the hub's key works there.
    private func canUseHubKey(_ login: ProviderAccounts.Login, rows: [AccountMachine]) -> Bool {
        let editable = editable(rows)
        return !editable.isEmpty && editable.allSatisfy { fleet.hubLogins(on: $0.0) == login.endpoint }
    }

    private func rotationHint(_ login: ProviderAccounts.Login) -> String {
        let fallbackOn = login.fallbackOn
        if !fallbackOn.isEmpty && fallbackOn.count < login.on.count {
            return "Fallback on \(fallbackOn.map(\.name).joined(separator: ", ")) only"
        }
        return "Fallback is used only once every primary is out"
    }

    // MARK: Danger zone

    /// Removing the login's account from a machine the user owns, once its sessions there are
    /// archived. A hub login has none: it leaves on the hub's Logins page.
    @ViewBuilder private func dangerZone(_ login: ProviderAccounts.Login, rows: [AccountMachine]) -> some View {
        let removable = rows.filter(\.removable)
        if !removable.isEmpty {
            DangerZone {
                SettingRow(label: "Remove account",
                           hint: removable.count == 1 ? "From \(removable[0].place.name); its config directory stays"
                               : "From one machine; its config directory stays") {
                    if removable.count == 1 {
                        DangerButton(title: "Remove account…") { ask(removable[0], login, rows: rows) }
                            .disabled(!removable[0].place.connected)
                            .accessibilityIdentifier("account-remove")
                    } else {
                        Menu {
                            ForEach(removable) { row in
                                Button(row.place.name) { ask(row, login, rows: rows) }.disabled(!row.place.connected)
                            }
                        } label: {
                            Text("Remove account…")
                        }
                        // The single machine's DangerButton's look, with its hit area.
                        .menuStyle(.button).buttonStyle(.danger).menuIndicator(.hidden)
                        .fixedSize()
                        .accessibilityIdentifier("account-remove")
                    }
                }
            }
        }
    }

    // MARK: Actions

    /// Asks before removing the row's account; once it was the login's last, leaves for
    /// Providers.
    private func ask(_ row: AccountMachine, _ login: ProviderAccounts.Login, rows: [AccountMachine]) {
        let client = fleet.client
        let pages = pages
        removing = row.removal(login.title, label: login.subtitle ?? "", provider: ModelCatalog.providerName(login.provider)) {
            let refused = await row.remove { try await client.send(hostId: $0, command: $1) }
            if refused == nil && rows.filter({ $0.account != nil }).count == 1 { pages.close() }
            return refused
        }
    }

    private func setUp(_ login: ProviderAccounts.Login, on place: ProviderAccounts.Place) {
        let taken = AccountDraft.taken(on: fleet.machines.first { $0.hostId == place.hostId },
                                       pending: fleet.activity.pendingIds(on: place.hostId))
        if place.needsInstall { fleet.install(login.provider, on: place.hostId) }
        setup = ProvidersView.Setup(hostId: place.hostId, draft: login.draft(taken: taken))
    }

    /// The accounts a change applies to: the login's, on every connected machine the user owns.
    private func editable(_ rows: [AccountMachine]) -> [(HostId, Account)] {
        rows.compactMap { row in
            guard let account = row.account, row.place.owner, row.place.connected else { return nil }
            return (row.place.hostId, account)
        }
    }

    private func saveLabel(_ rows: [AccountMachine]) {
        let label = label.trimmingCharacters(in: .whitespacesAndNewlines)
        let changed = editable(rows).filter { $0.1.label != label }
        guard !label.isEmpty, !changed.isEmpty else { return }
        Task {
            await saves.save("Display label") {
                for (hostId, account) in changed {
                    try await send(account, on: hostId, label: label, configDir: account.configDir, fallback: nil)
                }
            }
        }
    }

    private func saveRotation(_ rows: [AccountMachine]) {
        let chosen = fallback
        let changed = editable(rows).filter { $0.1.fallback != chosen }
        guard !changed.isEmpty else { return }
        Task {
            await saves.save("Rotation") {
                for (hostId, account) in changed {
                    try await send(account, on: hostId, label: account.label, configDir: account.configDir,
                                   fallback: chosen)
                }
            }
        }
    }

    private func saveEndpoint(_ rows: [AccountMachine]) {
        let url = endpoint.trimmingCharacters(in: .whitespacesAndNewlines)
        let changed = editable(rows).filter { $0.1.endpoint != nil && $0.1.endpoint != url }
        guard !changed.isEmpty else { return }
        guard AccountDraft.validEndpoint(url) else {
            saves.fail("Endpoint", "Use an http:// or https:// URL.")
            return
        }
        Task {
            await saves.save("Endpoint") {
                for (hostId, account) in changed {
                    _ = try await fleet.client.send(hostId: hostId, command: account.settings(
                        label: account.label, configDir: nil, fallback: nil, endpoint: url))
                }
                // Accounts on one endpoint are one login: follow it to its new id.
                if let provider = changed.first?.1.provider {
                    movedTo = ProviderAccounts.endpointKey(provider: provider, endpoint: url)
                }
            }
        }
    }

    private func saveKey(_ rows: [AccountMachine]) {
        let typed = key.trimmingCharacters(in: .whitespacesAndNewlines)
        let changed = editable(rows).filter { $0.1.endpoint != nil }
        guard !typed.isEmpty, !changed.isEmpty else { return }
        // Not kept once sent: the field goes back to "Unchanged".
        key = ""
        typingKey = false
        Task {
            await saves.save("Key") {
                for (hostId, account) in changed {
                    _ = try await fleet.client.send(hostId: hostId, command: account.settings(
                        label: account.label, configDir: nil, fallback: nil, key: typed))
                }
            }
        }
    }

    /// Has the login's accounts fetch each machine's key from its hub, in place of the key
    /// they hold.
    private func useHubKey(_ rows: [AccountMachine]) {
        let changed = editable(rows).filter { $0.1.endpoint != nil && $0.1.keySecret == nil }
        guard !changed.isEmpty else { return }
        key = ""
        Task {
            await saves.save("Key") {
                for (hostId, account) in changed {
                    _ = try await fleet.client.send(hostId: hostId, command: account.settings(
                        label: account.label, configDir: nil, fallback: nil, keySecret: AccountDraft.hubKeySecret))
                }
            }
        }
    }

    private func saveDirectory(_ row: AccountMachine) {
        guard let account = row.account else { return }
        let path = directory.trimmingCharacters(in: .whitespacesAndNewlines)
        guard path.isEmpty || AccountDraft.validPath(path) else {
            error = "Use an absolute path or a path starting with ~/."
            return
        }
        Task {
            do {
                try await send(account, on: row.place.hostId, label: account.label,
                               configDir: path.isEmpty ? nil : path, fallback: nil)
                error = nil
            } catch {
                self.error = "\(row.place.name): \(describe(error))"
            }
        }
    }

    /// Sets the account's settings on its machine; a nil `configDir` is the provider's default.
    private func send(_ account: Account, on hostId: HostId, label: String, configDir: String?,
                      fallback: Bool?) async throws {
        _ = try await fleet.client.send(hostId: hostId, command: account.settings(
            label: label, configDir: configDir, fallback: fallback))
    }
}
