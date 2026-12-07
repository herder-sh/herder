import Herder
import SwiftUI

/// Where a machine's sessions get their secrets from. Secrets live in a hub, in sets it grants
/// to hosts, and a machine fetches them only from the hub it is linked to, with Secrets on.
enum MachineSecrets: Equatable {
    /// The machine has not said yet.
    case asking
    /// The machine is a hub: it keeps secrets for others.
    case hub
    /// It fetches secrets from `hub`, which grants it `sets` sets, when this device can ask.
    case on(hub: String, sets: Int?)
    /// It is linked to `hub`, with Secrets off.
    case off(hub: String)
    /// It is linked to no hub.
    case none

    /// `hostId`'s secrets, from where it says it backs up (`link`), the hub that names when it
    /// is paired here, and that hub's sets when they were listed.
    init(hostId: HostId, link: BackupLink?, paired: Machine?, sets: [SecretSet]?) {
        switch link {
        case nil: self = .asking
        case .hub: self = .hub
        case .nowhere: self = .none
        case .linked(let linked):
            let name = paired?.name ?? "its hub"
            self = linked.secrets
                ? .on(hub: name, sets: sets.map { $0.filter { $0.hosts.contains(hostId) }.count })
                : .off(hub: name)
        }
    }

    /// "2 sets granted to this machine".
    static func granted(_ sets: Int?) -> String {
        switch sets {
        case nil: ""
        case 0: "No sets granted to this machine yet"
        case 1: "1 set granted to this machine"
        case let sets?: "\(sets) sets granted to this machine"
        }
    }
}

/// A machine's Secrets section: the hub it fetches secrets from, with the sets granted to it
/// and the way to that hub's Secrets tab, and the switch; or, with no hub, that Backup links
/// one. Members see only that its owners keep this.
// screen: machine-secrets
struct SecretsSection: View {
    let fleet: Fleet
    let machine: Machine
    @Environment(\.pages) private var pages
    /// The paired hub's secrets, listed when this device owns it.
    @State private var secrets: HubSecrets?

    var body: some View {
        SettingsList(title: "Secrets") {
            if machine.role == .owner {
                owned
            } else {
                EmptyRow(text: "Only its owners manage its secrets")
            }
        }
        .task(id: pairedOwnedHub?.hostId) {
            guard let hub = pairedOwnedHub else { return secrets = nil }
            let listed = HubSecrets(fleet: fleet, hub: hub.hostId)
            await listed.reload()
            secrets = listed
        }
    }

    @ViewBuilder private var owned: some View {
        let link = fleet.backupLinks[machine.hostId]
        switch MachineSecrets(hostId: machine.hostId, link: link, paired: linkedHub, sets: listedSets) {
        case .asking:
            SettingRow(label: "Secrets") { ProgressView().controlSize(.small) }
        case .hub:
            SettingRow(label: "Kept on this hub", hint: "In sets you choose machines for") {
                openSecrets(machine.hostId)
            }
        case .on(let hub, let sets):
            secretsSwitch(link, hub: hub, hint: pairedOwnedHub == nil
                              ? "That hub isn’t on this device as yours" : "Sessions here get the sets it gives this machine")
            if let paired = pairedOwnedHub {
                RowDivider()
                SettingRow(label: MachineSecrets.granted(sets).isEmpty ? "Sets for this machine" : MachineSecrets.granted(sets)) {
                    openSecrets(paired.hostId)
                }
            }
        case .off(let hub):
            secretsSwitch(link, hub: hub, hint: "Off: sessions here get none")
        case .none:
            // The hubs to link are Backup's, offered once there; linked, the switch shows here.
            EmptyRow(text: "No hub yet. Secrets come from the hub it backs up to, set under Backup.")
        }
    }

    private func openSecrets(_ hub: HostId) -> some View {
        Button("Open Secrets") { pages.open(.hub(hub, tab: .secrets)) }
            .buttonStyle(.secondary)
            .controlSize(.small)
    }

    /// The switch, named after the hub it fetches from.
    @ViewBuilder private func secretsSwitch(_ link: BackupLink?, hub: String, hint: String) -> some View {
        if case .linked(let linked) = link {
            HubLinkSwitch(fleet: fleet, hostId: machine.hostId, hub: linked, key: \.secrets,
                          label: "Fetch secrets from \(hub)", hint: hint)
        }
    }

    /// The paired hub the machine is linked to.
    private var linkedHub: Machine? {
        guard case .linked(let linked) = fleet.backupLinks[machine.hostId] else { return nil }
        return fleet.pairedHub(linked)
    }

    /// The linked hub, when this device owns it and can list its secrets.
    private var pairedOwnedHub: Machine? {
        linkedHub.flatMap { $0.role == .owner && $0.connection == .connected ? $0 : nil }
    }

    private var listedSets: [SecretSet]? {
        guard let secrets, secrets.hub == pairedOwnedHub?.hostId, case .loaded(let list) = secrets.list else { return nil }
        return list.sets
    }
}
