import Herder
import SwiftUI

/// An account to add, as the form has it: one login, one endpoint, or the hub's logins, for
/// every machine it is added on. Each machine gets the first id free there, named after the label.
struct AccountDraft {
    /// How the account signs in.
    enum Kind: Hashable {
        /// The provider's own login, in a terminal.
        case login
        /// An API server, `url` with `key`.
        case endpoint
        /// The provider logins in the CLIProxyAPI next to the machine's hub, with the client
        /// key the hub keeps for that machine: nothing to type.
        case hub
    }

    /// The secret on a machine's hub holding its CLIProxyAPI client key.
    static let hubKeySecret: SecretRef = "CLIPROXYAPI_KEY"

    /// The id to keep wherever it is free, as a login set up from another machine has; empty
    /// names it after the label.
    var id = ""
    var provider: Provider = "claude"
    var label = ""
    var configDir = ""
    /// How it signs in; other than a login only for a provider that can (see `supportsEndpoint`).
    var kind = Kind.login
    var url = ""
    /// The endpoint's client key; sent once, and never shown again.
    var key = ""

    /// The providers whose CLI herder can point at an endpoint.
    static func supportsEndpoint(_ provider: Provider) -> Bool {
        provider == "claude" || provider == "codex"
    }

    /// Whether the draft adds an endpoint account with a URL and key: chosen, for a provider
    /// that can.
    var usesEndpoint: Bool { kind == .endpoint && Self.supportsEndpoint(provider) }

    /// Whether the draft adds an account on each machine's hub logins: chosen, for a
    /// provider that can.
    var usesHub: Bool { kind == .hub && Self.supportsEndpoint(provider) }

    /// Whether it is sent to each machine as an endpoint account, rather than logged in to.
    var sendsEndpoint: Bool { usesEndpoint || usesHub }

    /// An `http` or `https` URL with a host, as the daemon takes for an endpoint.
    static func validEndpoint(_ text: String) -> Bool {
        guard let url = URL(string: text.trimmingCharacters(in: .whitespacesAndNewlines)),
              let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https" else { return false }
        return url.host?.isEmpty == false
    }

    /// Whether every field it needs is filled in and valid.
    var complete: Bool {
        guard problem == nil else { return false }
        guard usesEndpoint else { return true }
        return Self.validEndpoint(url) && clean(key) != nil
    }

    /// The first id not in `taken`: the provider's name, or with a name for the login (an email,
    /// whose local part counts, or a label), the provider and that name (`claude-sam`); then
    /// the same numbered from 2.
    static func nextId(provider: Provider, taken: [String], name: String? = nil) -> String {
        let slug = name.flatMap { $0.split(separator: "@", omittingEmptySubsequences: false).first }
            .map { String($0).lowercased().map { $0.isLetter || $0.isNumber || $0 == "." ? $0 : "-" } }
            .map { String($0).trimmingCharacters(in: CharacterSet(charactersIn: ".-")) }
        let base = slug.flatMap { $0.isEmpty || $0 == provider ? nil : "\(provider)-\($0)" } ?? provider
        if !taken.contains(base) { return base }
        var n = 2
        while taken.contains("\(base)-\(n)") { n += 1 }
        return "\(base)-\(n)"
    }

    /// The ids a new account on `machine` cannot take: its accounts, the logins it reports
    /// running (from any device), and `pending`, the logins this device started there.
    static func taken(on machine: Machine?, pending: [AccountId]) -> [String] {
        let running = machine?.terminals.compactMap { terminal -> AccountId? in
            if case .login(let id) = terminal.purpose { return id }
            return nil
        } ?? []
        return Array(Set((machine?.accounts.map(\.accountId) ?? []) + running + pending)).sorted()
    }

    /// The label shown until the user types one: the provider's name, numbered as `id` is.
    static func suggestedLabel(id: AccountId, provider: Provider) -> String {
        let name = ModelCatalog.providerName(provider)
        if id == provider { return name }
        if id.hasPrefix(provider + "-") { return "\(name) \(id.dropFirst(provider.count + 1))" }
        return id
    }

    /// What a machine whose ids are `taken` is asked to add: the draft's id where it is free,
    /// else the first free one; the label typed, else the suggested one.
    func account(taken: [String]) -> NewAccount {
        let kept = id.trimmingCharacters(in: .whitespacesAndNewlines)
        let id = !kept.isEmpty && !taken.contains(kept)
            ? kept : Self.nextId(provider: provider, taken: taken, name: clean(label) ?? (usesHub ? "hub" : nil))
        return NewAccount(accountId: id, provider: provider,
                          label: clean(label) ?? Self.suggestedLabel(id: id, provider: provider),
                          configDir: clean(configDir))
    }

    /// What a machine whose ids are `taken` is asked to add, as an endpoint account; on the
    /// hub's logins, at `hub`, where the machine reaches its hub's CLIProxyAPI. `nil`
    /// unless the draft is a complete one, and for the hub's logins on a machine without them.
    func endpointCommand(taken: [String], hub: String? = nil) -> CommandBody? {
        guard complete else { return nil }
        if usesHub {
            guard let hub else { return nil }
            let account = account(taken: taken)
            return .addEndpointAccount(accountId: account.accountId, provider: provider, label: account.label,
                                       endpoint: hub, key: nil, keySecret: Self.hubKeySecret)
        }
        guard usesEndpoint, let url = clean(url), let key = clean(key) else { return nil }
        let account = account(taken: taken)
        return .addEndpointAccount(accountId: account.accountId, provider: provider, label: account.label,
                                   endpoint: url, key: key)
    }

    var problem: String? {
        if usesHub { return nil }
        if usesEndpoint {
            if let url = clean(url), !Self.validEndpoint(url) { return "Use an http:// or https:// URL." }
            return nil
        }
        if let path = clean(configDir), !Self.validPath(path) {
            return "Use an absolute path or a path starting with ~/."
        }
        return nil
    }

    static func validPath(_ path: String) -> Bool {
        !path.contains("\0") && (path.hasPrefix("/") || path.hasPrefix("~/"))
    }

    private func clean(_ text: String) -> String? {
        let value = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return value.isEmpty ? nil : value
    }
}

extension Fleet {
    /// Starts adding `draft`'s account on each of `hostIds`: one login per machine, each in
    /// Activity, under the id free there.
    @discardableResult
    func addAccount(_ draft: AccountDraft, on hostIds: [HostId]) -> [JobKey] {
        hostIds.map { hostId in
            let taken = AccountDraft.taken(on: machines.first { $0.hostId == hostId },
                                           pending: activity.pendingIds(on: hostId))
            return addAccount(draft.account(taken: taken), on: hostId)
        }
    }

    /// Where `hostId` reaches its hub's CLIProxyAPI, as it last said; `nil` unless it is
    /// linked to a hub that runs one and holds its key.
    func hubLogins(on hostId: HostId) -> String? {
        guard case .linked(let link) = backupLinks[hostId] else { return nil }
        return link.cliproxyapi
    }

    /// Asks each of `hostIds` where it backs up, at once, for `hubLogins(on:)`; a machine
    /// that does not answer keeps what it said before.
    func refreshHubLogins(on hostIds: [HostId]) async {
        await withTaskGroup(of: Void.self) { group in
            for hostId in hostIds {
                group.addTask { _ = try? await self.backupLink(of: hostId) }
            }
        }
    }

    /// Adds `draft`'s endpoint account on each of `hostIds` at once, under the id free there;
    /// no terminal, as it has no login. On the hub's logins, each machine's is its own
    /// hub's. Returns why each machine that refused it did.
    func addEndpointAccount(_ draft: AccountDraft, on hostIds: [HostId]) async -> [HostId: String] {
        let commands = hostIds.compactMap { hostId -> (HostId, CommandBody)? in
            let taken = AccountDraft.taken(on: machines.first { $0.hostId == hostId },
                                           pending: activity.pendingIds(on: hostId))
            return draft.endpointCommand(taken: taken, hub: hubLogins(on: hostId)).map { (hostId, $0) }
        }
        let client = client
        return await withTaskGroup(of: (HostId, String?).self) { group in
            for (hostId, command) in commands {
                group.addTask {
                    do {
                        _ = try await client.send(hostId: hostId, command: command)
                        return (hostId, nil)
                    } catch {
                        return (hostId, describe(error))
                    }
                }
            }
            var failures: [HostId: String] = [:]
            for await (hostId, failure) in group { failures[hostId] = failure }
            return failures
        }
    }
}

/// A machine an account can be added on, or why it cannot be from this device.
struct AccountTarget: Equatable, Identifiable {
    let hostId: HostId
    let name: String
    /// Why an account cannot be added there from this device; `nil` when it can.
    let problem: String?
    /// Whether the provider's CLI is missing there and herder can install it.
    var installable = false
    /// Whether this device owns the machine: only an owner adds accounts, or sees a key field.
    var owner = true
    /// Where the machine reaches its hub's CLIProxyAPI, for an account on the hub's logins;
    /// `nil` when its hub runs none, or it is linked to none.
    var hub: String?

    var id: HostId { hostId }

    /// The machines that run sessions: a hub runs none, and a machine never connected has
    /// not said whether this device owns it. Adding an account is the owner's, on a connected
    /// machine with `provider`'s CLI. On the hub's logins (`usesHub`), only where `hubs`
    /// says the machine reaches them.
    static func all(_ machines: [Machine], provider: Provider, hubs: [HostId: String] = [:],
                    usesHub: Bool = false) -> [AccountTarget] {
        machines.filter { $0.hosts.isEmpty && $0.role != nil }.map { machine in
            let status = machine.providers.first { $0.provider == provider }
            let reachable = machine.role == .owner && machine.connection == .connected
            let missing = status?.installed == false
            let hub = hubs[machine.hostId]
            let problem: String? = if machine.role != .owner {
                "Member — can’t add accounts"
            } else if machine.connection != .connected {
                "Not connected"
            } else if usesHub && hub == nil {
                "No hub logins"
            } else if missing {
                "\(ModelCatalog.providerName(provider)) isn’t installed"
            } else {
                nil
            }
            return AccountTarget(hostId: machine.hostId, name: machine.name, problem: problem,
                                 installable: reachable && missing && status?.canInstall == true,
                                 owner: machine.role == .owner, hub: hub)
        }
    }
}

/// Adds an account on several machines at once: the provider, how it runs, the machines and
/// the label. Each machine's login runs in Activity, so the sheet closes once they start; an
/// endpoint account is sent to each machine, and the sheet closes once every one took it, or
/// says why a machine refused it.
// screen: add-account
struct AddAccountSheet: View {
    let fleet: Fleet
    /// The machine ticked to start with; without one, every machine it can be added on.
    var hostId: HostId?
    /// The provider a fresh form starts on.
    var initialProvider: Provider = "claude"
    /// The account to start from, as another machine has it.
    var initialDraft: AccountDraft?
    @State private var draft = AccountDraft()
    @State private var ticked: Set<HostId> = []
    @State private var started = false
    @State private var showsConfigDir = false
    @State private var sending = false
    /// Why each machine refused the endpoint account last sent.
    @State private var failures: [HostId: String] = [:]
    @Environment(\.dismiss) private var dismiss

    private var targets: [AccountTarget] {
        let hubs = fleet.machines.reduce(into: [HostId: String]()) { $0[$1.hostId] = fleet.hubLogins(on: $1.hostId) }
        return AccountTarget.all(fleet.machines, provider: draft.provider, hubs: hubs, usesHub: draft.usesHub)
    }
    private var chosen: [HostId] { Self.chosen(targets, ticked: ticked, failures: failures) }

    /// The ticked machines it can be added on now, in the list's order: not one that refused it.
    static func chosen(_ targets: [AccountTarget], ticked: Set<HostId>, failures: [HostId: String]) -> [HostId] {
        targets.filter { $0.problem == nil && failures[$0.hostId] == nil && ticked.contains($0.hostId) }.map(\.hostId)
    }

    var body: some View {
        SheetScaffold(title: "Add Account", height: Self.height(draft, machines: targets.count), hint: Self.hint(draft)) {
            AddAccountForm(draft: $draft, ticked: $ticked, showsConfigDir: $showsConfigDir, targets: targets,
                           installing: { fleet.activity.phase(JobKey(hostId: $0, kind: .install(draft.provider))) != .ended },
                           install: { fleet.install(draft.provider, on: $0) }, failures: failures)
        } footer: {
            Spacer()
            ActionButton(title: sending ? "Adding…" : Self.title(chosen.count, endpoint: draft.sendsEndpoint),
                         style: .primary) { add() }
            .disabled(chosen.isEmpty || !draft.complete || sending)
            .keyboardShortcut(.defaultAction)
        }
        .onChange(of: draft.provider) { failures = [:] }
        // Machines that have the hub's logins stay ticked as it is chosen; those without go.
        .onChange(of: draft.kind) { failures = [:] }
        .task {
            let owned = fleet.machines.filter { $0.hosts.isEmpty && $0.role == .owner && $0.connection == .connected }
            await fleet.refreshHubLogins(on: owned.map(\.hostId))
        }
        .onAppear {
            guard !started else { return }
            started = true
            draft = initialDraft ?? AccountDraft(provider: initialProvider)
            ticked = hostId.map { [$0] } ?? Set(targets.filter { $0.problem == nil }.map(\.hostId))
        }
    }

    private func add() {
        guard !chosen.isEmpty, draft.complete, !sending else { return }
        guard draft.sendsEndpoint else {
            fleet.addAccount(draft, on: chosen)
            dismiss()
            return
        }
        let hostIds = chosen
        sending = true
        Task {
            failures = await fleet.addEndpointAccount(draft, on: hostIds)
            sending = false
            // The machines that took it are done; those that refused say why, and can't be ticked.
            ticked.subtract(hostIds)
            if failures.isEmpty { dismiss() }
        }
    }

    static func title(_ machines: Int, endpoint: Bool = false) -> String {
        let verb = endpoint ? "Add" : "Log in"
        return machines == 1 ? "\(verb) on 1 machine" : "\(verb) on \(machines) machines"
    }

    static func hint(_ draft: AccountDraft) -> String {
        if draft.usesHub { return "Each machine uses its own key from the hub." }
        return draft.usesEndpoint ? "herder never shows the key again."
            : "Each machine opens the provider’s own sign-in."
    }

    /// The sheet's height on the Mac, to hug its form: the fields the kind asks for and a row
    /// for each machine.
    static func height(_ draft: AccountDraft, machines: Int) -> CGFloat {
        let fields: CGFloat = draft.usesEndpoint ? 250 : draft.usesHub ? 90 : 70
        let kind: CGFloat = AccountDraft.supportsEndpoint(draft.provider) ? 70 : 0
        return 330 + kind + fields + CGFloat(max(machines, 1)) * Theme.rowHeight
    }
}

/// The add-account form, on plain values so it can be drawn without a fleet.
struct AddAccountForm: View {
    @Binding var draft: AccountDraft
    @Binding var ticked: Set<HostId>
    @Binding var showsConfigDir: Bool
    let targets: [AccountTarget]
    let installing: (HostId) -> Bool
    let install: (HostId) -> Void
    /// Why each machine refused the endpoint account last sent.
    var failures: [HostId: String] = [:]

    static let providers: [Provider] = ["claude", "codex", "cursor", "opencode"]

    var body: some View {
        Field(label: "Provider") {
            Picker("Provider", selection: $draft.provider) {
                ForEach(Self.providers, id: \.self) { Text(ModelCatalog.providerName($0)).tag($0) }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .fixedSize()
            .accessibilityIdentifier("account-provider")
        }
        // An endpoint's key is the owner's to enter: a member sees no key field.
        if AccountDraft.supportsEndpoint(draft.provider) && targets.contains(where: \.owner) {
            Field(label: "Sign-in") {
                Picker("Sign-in", selection: $draft.kind) {
                    ForEach(Self.kinds(hub: targets.contains { $0.owner && $0.hub != nil }), id: \.value) {
                        Text($0.label).tag($0.value)
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .fixedSize()
                .accessibilityIdentifier("account-kind")
            }
        }
        Field(label: draft.sendsEndpoint ? "Add on" : "Log in on") {
            VStack(spacing: 0) {
                if targets.isEmpty {
                    Text("Pair a machine first.").font(Theme.body).foregroundStyle(Theme.secondary)
                        .padding(.horizontal, Theme.cellPadding).frame(minHeight: Theme.rowHeight)
                }
                ForEach(Array(targets.enumerated()), id: \.element.id) { index, target in
                    if index > 0 { RowDivider() }
                    machineRow(target)
                }
            }
            .surface()
        }
        Field(label: "Label") {
            InputBox(placeholder: ModelCatalog.providerName(draft.provider), text: $draft.label)
                .accessibilityIdentifier("account-label")
        }
        if draft.usesHub {
            Text("Runs on the provider logins in the CLIProxyAPI next to each machine’s hub; nothing to type.")
                .font(Theme.meta).foregroundStyle(Theme.secondary)
                .fixedSize(horizontal: false, vertical: true)
        } else if draft.usesEndpoint && targets.contains(where: \.owner) {
            Field(label: "Endpoint URL") {
                InputBox(placeholder: "http://127.0.0.1:8317", text: $draft.url, mono: true)
                    .accessibilityIdentifier("account-endpoint")
            }
            Field(label: "Key") {
                InputBox(placeholder: "The server’s client key", text: $draft.key, mono: true, secure: true)
                    .accessibilityIdentifier("account-key")
            }
            Text("A CLIProxyAPI on this machine or the hub, or a local model server. The server holds the provider’s credentials; herder keeps only its key.")
                .font(Theme.meta).foregroundStyle(Theme.secondary)
                .fixedSize(horizontal: false, vertical: true)
        } else {
            DisclosureGroup(isExpanded: $showsConfigDir) {
                InputBox(placeholder: "Chosen by herder, such as ~/.\(draft.provider)-work", text: $draft.configDir, mono: true)
                    .padding(.top, Space.p8)
            } label: {
                Text("Config directory").font(Theme.label).foregroundStyle(Theme.secondary)
            }
        }
        if let problem = draft.problem {
            Label(problem, systemImage: "exclamationmark.circle").font(Theme.meta).foregroundStyle(Theme.failure)
        }
    }

    /// "endpoint accounts are not supported" as a sentence: "Endpoint accounts are not supported".
    nonisolated static func sentence(_ text: String) -> String {
        text.prefix(1).uppercased() + text.dropFirst()
    }

    /// The ways to sign in: the hub's logins only when a machine reaches them.
    static func kinds(hub: Bool) -> [(value: AccountDraft.Kind, label: String, detail: String)] {
        var kinds: [(value: AccountDraft.Kind, label: String, detail: String)] = [
            (value: .login, label: "Log in", detail: "The provider’s own login"),
            (value: .endpoint, label: "Use an endpoint", detail: "An API server and its key"),
        ]
        if hub { kinds.append((value: .hub, label: "Use the hub’s logins", detail: "Its CLIProxyAPI, no key to type")) }
        return kinds
    }

    private func machineRow(_ target: AccountTarget) -> some View {
        // A machine that refused it reads as one it can't be added on: unticked, its reason dimmed.
        let problem = target.problem ?? failures[target.hostId].map(Self.sentence)
        let on = problem == nil && ticked.contains(target.hostId)
        return HStack(spacing: Space.p12) {
            Button {
                if ticked.contains(target.hostId) { ticked.remove(target.hostId) } else { ticked.insert(target.hostId) }
            } label: {
                HStack(spacing: Space.p12) {
                    Image(systemName: on ? "checkmark.square.fill" : "square")
                        .foregroundStyle(on ? Theme.accent : Theme.tertiary)
                    Text(target.name).foregroundStyle(problem == nil ? Theme.text : Theme.tertiary)
                    if let problem {
                        Text(problem).font(Theme.meta).foregroundStyle(Theme.tertiary)
                            .lineLimit(2).fixedSize(horizontal: false, vertical: true)
                    }
                    Spacer(minLength: Space.p8)
                }
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .disabled(problem != nil)
            .accessibilityIdentifier("account-machine-\(target.name)")
            if target.installable {
                if installing(target.hostId) {
                    Text("Installing…").font(Theme.meta).foregroundStyle(Theme.secondary)
                } else {
                    Button("Install") { install(target.hostId) }.buttonStyle(.secondary).controlSize(.small)
                }
            }
        }
        .font(Theme.body)
        .padding(.horizontal, Theme.cellPadding)
        .frame(minHeight: Theme.rowHeight)
    }
}

