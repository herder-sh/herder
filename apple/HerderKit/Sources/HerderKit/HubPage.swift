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
    @State private var newSet = ""
    @State private var editor: SecretEditor?
    @State private var error: String?

    enum Tab: Hashable {
        case overview, secrets, logins, usage
    }

    /// A set or a secret, asked about before it is deleted.
    enum Deleting: Hashable {
        case set(String)
        case secret(SecretInfo)

        /// What deleting it from the hub named `hub` asks first. A secret's value is gone for
        /// good, from every host the set is granted to.
        func action(hub: String, perform: @escaping @MainActor () async -> String?) -> DestructiveAction {
            switch self {
            case .set(let set):
                DestructiveAction(verb: "Delete", object: "set", identity: set, scope: .hub(hub),
                                  consequences: ["Its grants go with it. The hub deletes only an empty set, so no secret is lost."],
                                  recovery: "Create it again and grant it to its hosts.", perform: perform)
            case .secret(let secret):
                DestructiveAction(verb: "Delete", object: "secret", identity: secret.name, detail: "In the set \(secret.set)",
                                  scope: .hub(hub),
                                  consequences: ["Sessions that use it no longer get it."],
                                  irreversible: "Its value is deleted. To use it again, someone has to enter the value again.",
                                  perform: perform)
            }
        }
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
        let name = machine?.name ?? ""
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
                ProviderLoginsSection(logins: logins, hub: name, owner: owned,
                                      add: { adding = LoginAdder(logins: logins) },
                                      signInAgain: { adding = LoginAdder(logins: logins, again: $0) },
                                      remove: { confirming = removal(of: $0, hub: name) })
            } else if owned && tab == .usage {
                HubUsageSection(usage: usage, logins: logins, hub: name,
                                hostNames: Dictionary((machine?.hosts ?? []).map { ($0.hostId, $0.hostName) }) { a, _ in a })
            } else if owned && tab == .secrets {
                VStack(alignment: .leading, spacing: 18) { sets(machine) }
                if let error {
                    Text(error).font(.footnote).foregroundStyle(Theme.failure)
                        .accessibilityIdentifier("secrets-error")
                }
                audit(machine)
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
            AddProviderLoginSheet(adder: item.adder, hub: name)
        }
        .sheet(item: Binding(get: { editor.map(EditorItem.init) }, set: { if $0 == nil { editor = nil } })) { item in
            SecretEditorSheet(editor: item.editor)
        }
        .destructiveConfirmation($confirming)
    }

    /// What deleting one of the hub's logins asks first, the same as from the Providers list,
    /// naming it as the list of `among` does, never by its file.
    static func removal(of login: ProviderLogin, among: [ProviderLogin] = [], hub: String,
                        perform: @escaping @MainActor () async -> String?) -> DestructiveAction {
        let name = HubLogins.title(login, among: among)
        return .hubLogin(login.email ?? name, label: name,
                         provider: ModelCatalog.providerName(login.provider), hub: hub, perform: perform)
    }

    /// The sets, each with its secrets, and a field that creates one.
    @ViewBuilder private func sets(_ machine: Machine?) -> some View {
        HStack(spacing: 4) {
            SectionHeading(title: "Secrets")
            InfoButton(text: "Values are never shown again; replace one to change it.")
        }
        switch secrets.list {
        case .asking:
            ProgressView().frame(maxWidth: .infinity)
        case .failed(let why):
            failure(why)
        case .loaded:
            if secrets.sets.isEmpty {
                Text("No sets yet. A set groups secrets you grant to hosts together; create one below.")
                    .font(.subheadline).foregroundStyle(Theme.tertiary)
            }
            ForEach(secrets.sets, id: \.name) { set in
                SetCard(set: set, secrets: secrets, hosts: HubSecrets.hosts(of: set, hubHosts: machine?.hosts ?? []),
                        add: { editor = SecretEditor(secrets: secrets, set: set.name) },
                        replace: { editor = SecretEditor(secrets: secrets, replacing: $0) },
                        delete: { delete(.secret($0), on: machine) },
                        deleteSet: { delete(.set(set.name), on: machine) },
                        failed: { error = $0 })
            }
            Field(label: "New set", hint: "Lowercase letters, digits and hyphens, such as `prod` or `coingate-prod`.") {
                HStack(spacing: 10) {
                    InputBox(placeholder: "prod", text: $newSet, mono: true)
                        .accessibilityIdentifier("secret-set-name")
                    ActionButton(title: "Create", style: .secondary) {
                        await run {
                            try await secrets.createSet(newSet)
                            newSet = ""
                        }
                    }
                    .frame(width: 120)
                    .disabled(newSet.trimmingCharacters(in: .whitespaces).isEmpty)
                    .accessibilityIdentifier("secret-set-create")
                }
            }
        }
    }

    private func failure(_ why: String) -> some View {
        Text(why).font(.subheadline).foregroundStyle(Theme.failure)
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityIdentifier("secrets-error")
    }

    /// The latest fetches: which host's session read which secret, when.
    @ViewBuilder private func audit(_ machine: Machine?) -> some View {
        Field(label: "Recent access") {
            VStack(alignment: .leading, spacing: 8) {
                switch secrets.audit {
                case .asking:
                    EmptyView()
                case .failed(let why):
                    Text(why).foregroundStyle(Theme.failure)
                case .loaded(let entries) where entries.isEmpty:
                    Text("No session has fetched a secret yet.").foregroundStyle(Theme.tertiary)
                case .loaded(let entries):
                    ForEach(entries, id: \.id) { entry in
                        let host = machine?.hosts.first { $0.hostId == entry.hostId }?.hostName ?? entry.hostId
                        HStack(alignment: .firstTextBaseline, spacing: 10) {
                            Text("\(entry.set)/\(entry.name)").font(Theme.mono).foregroundStyle(Theme.text)
                            Text("\(host) · \(entry.sessionId ?? entry.purpose ?? "")").foregroundStyle(Theme.secondary).lineLimit(1)
                            Spacer()
                            Text(Self.ago(entry.at)).foregroundStyle(Theme.tertiary).monospacedDigit()
                        }
                    }
                }
            }
            .font(.footnote)
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(.card, in: .rect(cornerRadius: Radius.lg))
        }
    }

    static func ago(_ at: String) -> String {
        let age = Timestamp.age(Timestamp.date(at), now: .now)
        return age == "now" || age.isEmpty ? age : "\(age) ago"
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
        Self.removal(of: login, among: logins.logins, hub: hub) { await attempt { try await logins.remove(login) } }
    }

    /// Asks before deleting a set or a secret from the hub `machine`.
    private func delete(_ deleting: Deleting, on machine: Machine?) {
        confirming = deleting.action(hub: machine?.name ?? "") {
            await attempt {
                switch deleting {
                case .set(let set): try await secrets.deleteSet(set)
                case .secret(let secret): try await secrets.deleteSecret(secret)
                }
            }
        }
    }
}

/// The login being added, as a sheet item.
private struct AdderItem: Identifiable {
    let adder: LoginAdder
    var id: ObjectIdentifier { ObjectIdentifier(adder) }
}

/// The editor as a sheet item: one per editor opened.
private struct EditorItem: Identifiable {
    let editor: SecretEditor
    var id: ObjectIdentifier { ObjectIdentifier(editor) }
}

/// A set: the hosts it is granted to, each a switch, and its secrets.
private struct SetCard: View {
    let set: SecretSet
    let secrets: HubSecrets
    let hosts: [(id: HostId, name: String?)]
    let add: () -> Void
    let replace: (SecretInfo) -> Void
    let delete: (SecretInfo) -> Void
    let deleteSet: () -> Void
    let failed: (String) -> Void
    /// Grants being changed, until the hub lists the set again.
    @State private var asked: [HostId: Bool] = [:]

    var body: some View {
        let inSet = secrets.secrets(in: set.name)
        Card {
            VStack(alignment: .leading, spacing: 12) {
                HStack(spacing: 8) {
                    Image(systemName: "key").foregroundStyle(Theme.secondary)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(set.name).font(.headline.monospaced()).foregroundStyle(Theme.text)
                            .lineLimit(1).truncationMode(.middle)
                        Text(inSet.count == 1 ? "1 secret" : "\(inSet.count) secrets")
                            .font(.caption).foregroundStyle(Theme.tertiary)
                    }
                    Spacer()
                    IconButton(symbol: "plus", help: "Add Secret", action: add)
                        .accessibilityIdentifier("secret-add-\(set.name)")
                    IconButton(symbol: "trash", help: "Delete Set", action: deleteSet)
                }
                SectionHeading(title: "Granted to")
                if hosts.isEmpty {
                    Text("No host backs up to this hub yet.").font(.footnote).foregroundStyle(Theme.tertiary)
                }
                ForEach(hosts, id: \.id) { host in
                    let granted = set.hosts.contains(host.id)
                    Toggle(isOn: Binding(get: { asked[host.id] ?? granted }, set: { grant($0, host.id) })) {
                        Text(host.name ?? host.id).font(.subheadline).foregroundStyle(Theme.text)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .toggleStyle(.settings)
                    .disabled(asked[host.id] != nil)
                    .accessibilityIdentifier("secret-grant-\(set.name)-\(host.id)")
                }
                SectionHeading(title: "Secrets")
                if inSet.isEmpty {
                    Text("No secrets in this set.").font(.footnote).foregroundStyle(Theme.tertiary)
                }
                ForEach(inSet, id: \.name) { secret in
                    SecretRow(secret: secret, replace: { replace(secret) }, delete: { delete(secret) })
                }
            }
        }
        .onChange(of: set.hosts) { asked = [:] }
    }

    private func grant(_ on: Bool, _ host: HostId) {
        asked[host] = on
        Task {
            do {
                try await secrets.setGranted(on, set: set.name, host: host)
            } catch {
                failed(describe(error))
            }
            asked[host] = nil
        }
    }
}

/// A secret: its name, what it is for, and when it was last saved; never its value.
private struct SecretRow: View {
    let secret: SecretInfo
    let replace: () -> Void
    let delete: () -> Void

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            VStack(alignment: .leading, spacing: 3) {
                Text(secret.name).font(Theme.mono).foregroundStyle(Theme.text)
                Text(secret.description).font(.caption).foregroundStyle(Theme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                Text("Updated \(HubPage.ago(secret.updatedAt))").font(.caption2).foregroundStyle(Theme.tertiary)
            }
            Spacer()
            IconButton(symbol: "arrow.triangle.2.circlepath", help: "Replace Value", action: replace)
                .accessibilityIdentifier("secret-replace-\(secret.set)-\(secret.name)")
            IconButton(symbol: "trash", help: "Delete Secret", action: delete)
                .accessibilityIdentifier("secret-delete-\(secret.set)-\(secret.name)")
        }
        .padding(10)
        .background(.card, in: .rect(cornerRadius: Radius.lg))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("secret-\(secret.set)-\(secret.name)")
    }
}

/// Adds a secret to a set or replaces one: its name, description and value, typed into a
/// secure field or read from a file, which keeps a multi-line value such as a PEM key whole.
/// The value is gone once saved, or refused.
private struct SecretEditorSheet: View {
    @Bindable var editor: SecretEditor
    @Environment(\.dismiss) private var dismiss
    @State private var choosingFile = false

    var body: some View {
        SheetScaffold(title: editor.replacing ? "Replace \(editor.name)" : "Add Secret",
                      subtitle: "In the set \(editor.set)", height: 420,
                      hint: editor.replacing ? "The value it holds now is never shown." : "The value is never shown again once saved.") {
            Field(label: "Name") {
                InputBox(placeholder: "API_KEY", text: $editor.name, mono: true)
                    .disabled(editor.replacing)
                    .accessibilityIdentifier("secret-name")
            }
            Field(label: "Description") {
                InputBox(placeholder: "What it is for, such as deploys to staging", text: $editor.description)
                    .accessibilityIdentifier("secret-description")
            }
            Field(label: "Value") {
                HStack(spacing: 8) {
                    if let file = editor.file {
                        fromFile(file)
                    } else {
                        valueField
                    }
                    PillButton(title: "Add from file…") { choosingFile = true }
                        .accessibilityIdentifier("secret-from-file")
                }
            }
            if let error = editor.error {
                Text(error).font(.footnote).foregroundStyle(Theme.failure)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("secret-error")
            }
        } footer: {
            Spacer()
            ActionButton(title: editor.replacing ? "Replace" : "Save", style: .primary) {
                if await editor.save() { dismiss() }
            }
            .frame(maxWidth: 200)
            .disabled(editor.sending)
            .accessibilityIdentifier("secret-save")
        }
        .fileImporter(isPresented: $choosingFile, allowedContentTypes: [.item]) { result in
            if case .success(let url) = result { editor.read(url) }
        }
    }

    /// The file the value was read from, never the value, with a way to drop it.
    private func fromFile(_ file: String) -> some View {
        HStack(spacing: 8) {
            Image(systemName: "doc.text").foregroundStyle(Theme.secondary)
            Text("From \(file) (\(editor.value.text.utf8.count) B)")
                .font(.subheadline).foregroundStyle(Theme.text).lineLimit(1).truncationMode(.middle)
            Spacer(minLength: 0)
            IconButton(symbol: "xmark", help: "Type a Value Instead") { editor.clearFile() }
        }
        .padding(.horizontal, 12)
        .frame(maxWidth: .infinity, minHeight: 44)
        .background(.card, in: .rect(cornerRadius: Radius.lg))
        .overlay(RoundedRectangle(cornerRadius: Radius.lg).strokeBorder(Theme.stroke))
        .accessibilityIdentifier("secret-file")
    }

    /// A typed value, in a secure field, which takes one line.
    private var valueField: some View {
        SecureField("Value", text: $editor.value.text)
            .textFieldStyle(.plain)
            .font(Theme.mono)
            .foregroundStyle(Theme.text)
            .autocorrectionDisabled()
            #if os(iOS)
            .textInputAutocapitalization(.never)
            #endif
            .padding(12)
            .frame(minHeight: 44)
            .background(.card, in: .rect(cornerRadius: Radius.lg))
            .overlay(RoundedRectangle(cornerRadius: Radius.lg).strokeBorder(Theme.stroke))
            .accessibilityIdentifier("secret-value")
    }
}

/// A hub's overview: a row per machine that backs up to it, with how current the hub's copy
/// of it is, and the hub's sessions and size above them.
struct HubOverview: View {
    let fleet: Fleet
    let hub: HubStats
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    #endif

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            SectionHeader(title: "Machines", count: hub.hosts.count) {
                Text(summary).font(Theme.meta.monospacedDigit()).foregroundStyle(Theme.tertiary)
                    .help(Self.breakdown(hub.byState))
            }
            if hub.hosts.isEmpty {
                EmptyState(symbol: "externaldrive", title: "No machine backs up here yet",
                           message: "Turn on Backup on a machine’s page to keep its sessions on this hub.")
                    .surface()
            } else {
                SortableTable("hub.hosts", rows: hub.hosts, sortedBy: TableSort(column: "Machine"), columns: columns)
            }
        }
    }

    /// "7 sessions · 245 MB".
    private var summary: String {
        [hub.sessions == 1 ? "1 session" : "\(hub.sessions) sessions", hub.size].compactMap(\.self).joined(separator: " · ")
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
            SortableColumn("Machine", value: \.name) { host in
                HStack(spacing: Space.p8) {
                    Text(host.name).font(Theme.label).foregroundStyle(Theme.text).lineLimit(1)
                    if !host.online { Badge("Offline", tone: .neutral, dot: true) }
                }
            },
            SortableColumn("Backed up", width: compact ? nil : 220, value: { $0.freshness.behind(now: now) }) { host in
                FreshnessCell(host: host, now: now)
            },
        ]
        if !compact {
            columns.append(SortableColumn("Sessions", width: 80, alignment: .trailing, value: \.sessions) { host in
                Text("\(host.sessions)").font(Theme.body.monospacedDigit()).foregroundStyle(Theme.text)
            })
            // An empty column says nothing: it shows once a machine has a project.
            if hub.hosts.contains(where: { !$0.topProjects.isEmpty }) {
                columns.append(SortableColumn("Busiest projects") { host in
                    Text(host.topProjects.map(\.name).joined(separator: ", "))
                        .font(Theme.meta).foregroundStyle(Theme.secondary).lineLimit(1)
                })
            }
        }
        return columns
    }

    /// "3 running · 1 needs you · 49 idle": the sessions' states, on hover over their count.
    nonisolated static func breakdown(_ byState: [SessionState: Int]) -> String {
        let order: [SessionState] = [.running, .needsYou, .waiting, .idle, .done, .error, .moved, .archived]
        return order.compactMap { state in byState[state].map { "\($0) \(state.label.lowercased())" } }
            .joined(separator: " · ")
    }
}

/// How current the hub's copy of a machine is: "Caught up" with its last batch, or "6 h behind"
/// with a "Why?" that explains it.
private struct FreshnessCell: View {
    let host: HubStats.Host
    let now: Date
    @State private var explaining = false

    var body: some View {
        HStack(spacing: Space.p6) {
            if let why = host.freshness.why(host: host.name, now: now) {
                Badge(host.freshness.label(now: now), tone: .warning, dot: true)
                Button("Why?") { explaining.toggle() }
                    .buttonStyle(.ghost)
                    .controlSize(.small)
                    .accessibilityIdentifier("freshness-why-\(host.id)")
                    .popover(isPresented: $explaining) {
                        Text(why)
                            .font(Theme.body)
                            .foregroundStyle(Theme.text)
                            .fixedSize(horizontal: false, vertical: true)
                            .frame(width: 300, alignment: .leading)
                            .padding(Space.p16)
                            .presentationCompactAdaptation(.popover)
                    }
            } else {
                Badge(host.freshness.label(now: now), tone: .success, dot: true)
                if let last = host.lastBatch ?? { if case .caughtUp(let last) = host.freshness { last } else { nil } }() {
                    RelativeTime(date: last).font(Theme.meta).foregroundStyle(Theme.tertiary).lineLimit(1)
                }
            }
        }
    }
}
