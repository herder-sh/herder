import Foundation
import Herder

/// What renaming or removing a login from the Providers list changes, for this device's user:
/// one of a hub's logins changes on the hub, once for every host, and only for the hub's owners;
/// a machine's own login changes on each machine the user owns.
enum LoginTarget: Equatable {
    /// One of the hub's logins, by its name on the hub.
    case hubLogin(hub: HostId, name: String)
    /// The login's accounts on the machines the user owns.
    case accounts([AccountMachine])

    /// What the user may change of `login` over `machines`; nil when they own none of it.
    init?(_ login: ProviderAccounts.Login, machines: [Machine]) {
        if let name = login.hubLogin {
            guard let hub = login.hub, hub.owner else { return nil }
            self = .hubLogin(hub: hub.hostId, name: name)
        } else {
            let rows = AccountMachine.rows(login, machines: machines, summaries: []).filter(\.removable)
            guard !rows.isEmpty else { return nil }
            self = .accounts(rows)
        }
    }

    /// Whether it changes on the hub, for every host at once.
    var onHub: Bool {
        if case .hubLogin = self { true } else { false }
    }

    /// Whether the login's label is the user's to change: the hub's proxy is named for what it
    /// is, so has none shown.
    static func renamable(_ login: ProviderAccounts.Login) -> Bool { !login.isHubProxy }
}

extension LoginTarget {
    /// Removing `login` as `DestructiveConfirmation` states it: one of a hub's logins goes from
    /// every machine on the hub and cannot be brought back by herder; a machine's account goes
    /// from that machine only. `row` is the machine chosen when the login is on several; nil
    /// while one is still to be chosen.
    func removal(of login: ProviderAccounts.Login, row: AccountMachine? = nil,
                 perform: @escaping @MainActor () async -> String?) -> DestructiveAction? {
        let provider = ModelCatalog.providerName(login.provider)
        switch self {
        case .hubLogin(_, let name):
            return DestructiveAction(
                verb: "Remove", object: "\(provider) login", identity: login.title, detail: name,
                scope: .hub(login.hub?.name ?? ""),
                consequences: ["The hub’s CLIProxyAPI drops the login and its tokens.",
                               "Sessions on it, on every machine of the hub, move to the hub’s other logins."],
                recovery: nil, perform: perform)
        case .accounts(let rows):
            guard let row = row ?? (rows.count == 1 ? rows.first : nil) else { return nil }
            let endpoint = row.account?.endpoint != nil
            let machine = row.place.name
            var consequences: [String] = []
            if row.sessions > 0 {
                consequences.append(row.sessions == 1 ? "1 open session on \(machine) uses it; archive it first."
                                    : "\(row.sessions) open sessions on \(machine) use it; archive them first.")
            }
            if endpoint { consequences.append("\(machine) forgets the endpoint and its client key.") }
            return DestructiveAction(
                verb: "Remove", object: endpoint ? "\(provider) endpoint account" : "\(provider) login",
                identity: login.title, detail: row.account?.accountId ?? "", scope: .machine(machine),
                consequences: consequences,
                recovery: endpoint ? nil
                    : "The login stays in its config directory on \(machine), so adding it again there finds it signed in.",
                perform: perform)
        }
    }
}

/// Renames and removes logins from the Providers list, through `send`; each returns the
/// refusal to show, nil once done.
@MainActor struct LoginChanges {
    typealias Send = @MainActor (HostId, CommandBody) async throws -> CommandResult

    let send: Send

    init(send: @escaping Send) {
        self.send = send
    }

    init(fleet: Fleet) {
        let client = fleet.client
        self.init { try await client.send(hostId: $0, command: $1) }
    }

    /// Removes one of the hub's logins, as its Logins tab's Remove does; or the login's account
    /// from `row`'s machine.
    func remove(_ target: LoginTarget, row: AccountMachine? = nil) async -> String? {
        switch target {
        case .hubLogin(let hub, let name):
            let logins = HubLogins(hub: hub) { try await send(hub, $0) }
            do {
                try await logins.remove(named: name)
                return nil
            } catch {
                return describe(error)
            }
        case .accounts(let rows):
            guard let row = row ?? (rows.count == 1 ? rows.first : nil) else { return nil }
            return await row.remove(through: send)
        }
    }

    /// Names the login `label` on the hub, or on each of its machines the user owns and reaches.
    /// An empty label gives one of the hub's logins back its email; a machine's login keeps its
    /// label, as it needs one.
    func rename(_ target: LoginTarget, to label: String) async -> String? {
        let label = label.trimmingCharacters(in: .whitespacesAndNewlines)
        switch target {
        case .hubLogin(let hub, let name):
            do {
                _ = try await send(hub, .setProviderLogin(name: name, label: label, fallback: nil))
                return nil
            } catch {
                return describe(error)
            }
        case .accounts(let rows):
            guard !label.isEmpty else { return nil }
            var refusals: [String] = []
            for row in rows where row.place.connected {
                guard let account = row.account, account.label != label else { continue }
                do {
                    _ = try await send(row.place.hostId, account.settings(label: label, configDir: account.configDir,
                                                                          fallback: nil))
                } catch {
                    refusals.append("\(row.place.name): \(describe(error))")
                }
            }
            return refusals.isEmpty ? nil : refusals.joined(separator: "\n")
        }
    }
}
