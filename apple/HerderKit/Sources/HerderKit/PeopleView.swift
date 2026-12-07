import Herder
import SwiftUI

/// The People section of Hub and a machine's page: one row per person, you first, each with
/// their role across your machines as a menu. A row opens the person's sheet (`PersonSheet`),
/// or You for you. Machines never show as people.
// screen: people
struct PeopleView: View {
    let directory: Directory
    /// Sets a person's role on one machine, or on every machine for nil; a nil role takes
    /// their access away.
    let setRole: (Directory.Person, Role?, HostId?) -> Void
    /// Shows a person: their sheet, or You for you.
    let show: (Directory.Person) -> Void
    let invite: () -> Void

    static let legend = "Owners can do everything, terminals included. Members drive sessions and never get a terminal."

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            SectionHeader(title: "People", count: directory.everyone.count) {
                InfoButton(text: Self.legend)
            }
            SettingsGroup {
                ForEach(directory.everyone) { person in
                    row(person, mine: person.id == directory.me.id)
                    RowDivider()
                }
                AddRow(title: "Invite a teammate…", action: invite)
                    .accessibilityIdentifier("people-invite")
            }
        }
    }

    private func row(_ person: Directory.Person, mine: Bool) -> some View {
        DataRow(title: person.name, subtitle: Self.subtitle(directory, person), open: { show(person) }) {
            Avatar(name: person.name, id: person.id, size: 28)
        } accessories: {
            if mine {
                Badge("You")
                Text(directory.fleetRole(person).title).font(Theme.body).foregroundStyle(Theme.secondary)
            } else {
                ValueMenu(title: "Role of \(person.name)", selection: Binding(
                    get: { directory.fleetRole(person) },
                    set: { role in
                        switch role {
                        case .owner: setRole(person, .owner, nil)
                        case .member: setRole(person, .member, nil)
                        case .custom: show(person)
                        }
                    }), label: directory.fleetRole(person).title) {
                    Text("Owner on all").tag(Directory.FleetRole.owner)
                    Text("Member on all").tag(Directory.FleetRole.member)
                    Text("Per machine…").tag(Directory.FleetRole.custom)
                }
                .controlSize(.small)
            }
        }
        .accessibilityIdentifier("person-\(person.id)")
    }

    /// The line under a person's name: where they can do what when it differs per machine,
    /// else how many devices they use, which tells two people of one name apart.
    nonisolated static func subtitle(_ directory: Directory, _ person: Directory.Person) -> String {
        if directory.fleetRole(person) == .custom { return directory.scope(person) }
        let devices = directory.devices(of: person).count
        return devices == 0 ? "No devices yet" : devices == 1 ? "1 device" : "\(devices) devices"
    }
}

/// A teammate's sheet: their role on all your machines or on each one, their devices, each
/// signed out on its own, and Remove, which takes them off every machine the sheet covers.
// screen: person
struct PersonSheet: View {
    let directory: Directory
    let person: Directory.Person
    /// Why the last change failed.
    var error: String?
    /// Sets their role on one machine, or on every machine for nil; nil takes their access away.
    let setRole: (Role?, HostId?) -> Void
    let signOut: (Directory.Device) -> Void
    /// Folds them into you, when they are really you.
    let itsMe: () -> Void
    @State private var perMachine = false
    @State private var confirming: DestructiveAction?
    @State private var removed = false
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let devices = directory.devices(of: person)
        DetailSheet(title: person.name, destructive: "Remove from \(Self.scope(directory).place)…",
                    onDestructive: { confirming = removal(devices) }) {
            Text(Self.summary(directory, person))
                .font(Theme.body).foregroundStyle(Theme.secondary)
            if let error {
                Callout(.danger, title: "That change didn’t go through", message: error)
                    .accessibilityIdentifier("people-error")
            }
            FormField(label: "Role", help: role.wrappedValue == .custom ? "" : InviteForm.meaning(role.wrappedValue == .owner ? .owner : .member)) {
                Picker("Role", selection: role) {
                    Text("Owner on all").tag(Directory.FleetRole.owner)
                    Text("Member on all").tag(Directory.FleetRole.member)
                    Text("Per machine").tag(Directory.FleetRole.custom)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
            }
            if role.wrappedValue == .custom {
                SettingsList(title: "Machines") {
                    ForEach(Array(directory.columns.enumerated()), id: \.element.id) { index, machine in
                        if index > 0 { RowDivider() }
                        machineRow(machine)
                    }
                }
            }
            if !devices.isEmpty {
                VStack(alignment: .leading, spacing: Space.p8) {
                    SectionHeader("Devices", count: devices.count)
                    SettingsGroup {
                        ForEach(Array(devices.enumerated()), id: \.element.id) { index, device in
                            if index > 0 { RowDivider() }
                            deviceRow(device)
                        }
                    }
                }
            }
            VStack(alignment: .leading, spacing: Space.p8) {
                SectionHeader("Same person?")
                Text("If \(person.name) is you from an earlier setup, fold them into you. "
                    + "Approve with the passkey \(person.name) was made with.")
                    .font(Theme.meta).foregroundStyle(Theme.tertiary)
                    .fixedSize(horizontal: false, vertical: true)
                Button("This Is Me…", action: itsMe)
                    .buttonStyle(.secondary)
                    .controlSize(.small)
            }
        }
        .destructiveConfirmation($confirming)
        .onChange(of: confirming == nil) {
            if confirming == nil && removed { dismiss() }
        }
    }

    /// "Different per machine · 2 devices".
    nonisolated static func summary(_ directory: Directory, _ person: Directory.Person) -> String {
        let role = switch directory.fleetRole(person) {
        case .owner: "Owner on all your machines"
        case .member: "Member on all your machines"
        case .custom: "Different per machine"
        }
        let devices = directory.devices(of: person).count
        return devices == 0 ? role : "\(role) · \(devices == 1 ? "1 device" : "\(devices) devices")"
    }

    /// The machines this sheet covers, as a removal's scope: the one machine of a machine's
    /// page, else all of yours.
    nonisolated static func scope(_ directory: Directory) -> Scope {
        directory.columns.count == 1 ? .machine(directory.columns[0].name) : .allMachines
    }

    /// What tells `person` apart from someone of the same name, as a removal's second line:
    /// their summary, or nothing when no one else has their name.
    nonisolated static func namesake(_ directory: Directory, _ person: Directory.Person) -> String {
        directory.everyone.contains { $0.id != person.id && $0.name == person.name } ? summary(directory, person) : ""
    }

    /// What tells `device` apart from another of theirs with the same title: where it is, and
    /// when it was last seen; nothing when it has no namesake.
    nonisolated static func namesake(_ device: Directory.Device, among devices: [Directory.Device], now: Date = .now) -> String {
        devices.contains { $0.id != device.id && $0.title == device.title } ? "\(device.reach), seen \(device.seen(now: now))" : ""
    }

    /// Takes them off every machine the sheet covers.
    func removal(_ devices: [Directory.Device]) -> DestructiveAction {
        let place = Self.scope(directory).place
        var consequences = ["\(person.name) loses access to \(place)."]
        if !devices.isEmpty {
            consequences.append(devices.count == 1 ? "Their device is signed out of \(place)."
                : "Their \(devices.count) devices are signed out of \(place).")
        }
        return DestructiveAction(verb: "Remove", object: "person", identity: person.name, detail: Self.namesake(directory, person),
                                 scope: Self.scope(directory), consequences: consequences,
                                 recovery: "Invite them again; they join with the passkey they have.") {
            setRole(nil, nil)
            removed = true
            return nil
        }
    }

    /// Signs one device of theirs out of every machine it is on.
    func signOutConfirmation(_ device: Directory.Device) -> DestructiveAction {
        let names = directory.columns.filter { device.paired[$0.id] != nil }.map(\.name)
        let scope: Scope = names.count > 1 && names.count == directory.columns.count
            ? .allMachines : .machine(Directory.list(names))
        return DestructiveAction(verb: "Sign out", object: "device", identity: "\(person.name)’s \(device.title)",
                                 detail: Self.namesake(device, among: directory.devices(of: person)), scope: scope, preposition: "of",
                                 consequences: ["Sessions open on it stop updating until \(person.name) signs in again."],
                                 recovery: "\(person.name) signs in on it with their passkey.") {
            signOut(device)
            return nil
        }
    }

    /// Owner or Member on every machine sets it at once; Per machine shows each machine's.
    private var role: Binding<Directory.FleetRole> {
        Binding(get: { perMachine ? .custom : directory.fleetRole(person) }, set: { role in
            perMachine = role == .custom
            switch role {
            case .owner: setRole(.owner, nil)
            case .member: setRole(.member, nil)
            case .custom: break
            }
        })
    }

    private func machineRow(_ machine: Directory.Column) -> some View {
        DataRow(title: machine.name, open: nil) {
            EmptyView()
        } accessories: {
            ValueMenu(title: "\(person.name) on \(machine.name)",
                      selection: Binding(get: { person.roles[machine.id] }, set: { setRole($0, machine.id) }),
                      label: Self.access(person.roles[machine.id])) {
                Text("Owner").tag(Role?.some(.owner))
                Text("Member").tag(Role?.some(.member))
                Text("No access").tag(Role?.none)
            }
            .controlSize(.small)
        } menu: {
            EmptyView()
        }
    }

    /// "Owner", "Member", "No access".
    nonisolated static func access(_ role: Role?) -> String {
        role == .owner ? "Owner" : role == .member ? "Member" : "No access"
    }

    private func deviceRow(_ device: Directory.Device) -> some View {
        DataRow(title: device.title, subtitle: device.kind == .terminal ? "Signed in with herder login" : device.reach, open: nil) {
            Image(systemName: device.symbol).font(.body).foregroundStyle(Theme.secondary).frame(width: 28)
        } accessories: {
            EmptyView()
        } menu: {
            Button("Sign Out of \(device.paired.count == 1 ? "1 Machine" : "\(device.paired.count) Machines")…",
                   systemImage: "rectangle.portrait.and.arrow.right", role: .destructive) {
                confirming = signOutConfirmation(device)
            }
        }
    }
}
